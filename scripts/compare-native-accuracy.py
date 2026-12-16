"""Check an isolated GPUI build against the Python engine on the same offline WAVs.

Run with the reference checkout's locked 'whisper' extra. Model installation is
deliberately separate. Neither process opens an audio device or inserts text.
Only the stdin pipe carries recognition results between implementations.
"""

import argparse
import asyncio
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path


def arguments():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("--native", required=True, type=Path)
    parser.add_argument("--profile", required=True, type=Path, help="Disposable native profile")
    parser.add_argument("--model", required=True, help="Installed ID or all for the entire catalog")
    parser.add_argument("--threads", type=int, default=4)
    parser.add_argument(
        "--output",
        type=Path,
        required=True,
        help="New JSON file, or a new directory for --model all",
    )
    parser.add_argument(
        "--reference-source",
        type=Path,
        default=Path(__file__).resolve().parents[1],
        help="Root of the Caelum checkout that provides the reference engine",
    )
    parser.add_argument("--reference-worker", action="store_true", help=argparse.SUPPRESS)
    return parser.parse_args()


def fingerprint(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


async def reference(args):
    sys.path.insert(0, str(args.reference_source.resolve() / "python"))
    from caelum.audio import read_wav
    from caelum.config import load
    from caelum.local_stt import LocalEngine
    from caelum.models import get_model, installed
    from caelum.providers import offline_cleanup

    root = args.profile.resolve() / "data/models"
    if not installed(args.model, root, full=True):
        raise ValueError("Install and verify the selected model in the test profile first")
    config_path = args.profile.resolve() / "config/config.toml"
    hashes = {str(config_path): fingerprint(config_path) if config_path.exists() else None}
    config = load(config_path)
    source = args.manifest.resolve(strict=True)
    fixtures = json.loads(source.read_text(encoding="utf-8-sig"))
    if not isinstance(fixtures, list) or not fixtures:
        raise ValueError("Expected a nonempty list of benchmark fixtures")
    identifiers = set()
    for fixture in fixtures:
        name = fixture.get("id")
        if not isinstance(name, str) or not name.strip() or name in identifiers:
            raise ValueError("Every benchmark fixture needs a unique, nonempty id")
        identifiers.add(name)
        for key in ("audio", "reference"):
            if fixture.get(key):
                path = (source.parent / fixture[key]).resolve(strict=True)
                hashes[str(path)] = fingerprint(path)
                fixture[key] = str(path)
    engine = LocalEngine(
        root=root,
        threads=args.threads,
        language=config.stt.language,
        vocabulary=config.stt.vocabulary,
        silence_dbfs=config.app.silence_dbfs,
        device="cpu",
        prefer_cuda=False,
    )
    try:
        await engine.load(args.model)
        for fixture in fixtures:
            audio = read_wav(Path(fixture["audio"]))
            transcript = await engine.transcribe(audio)
            fixture["baseline"] = {
                "raw": transcript.text,
                "final": offline_cleanup(
                    transcript.text,
                    config.cleanup.replacements,
                    transcript.language or config.stt.language,
                ),
            }
    finally:
        await engine.aclose()
    result = {"fixtures": fixtures, "revision": get_model(args.model)["revision"], "inputs": hashes}
    sys.stdout.buffer.write(json.dumps(result, ensure_ascii=True).encode("ascii"))


def check_inputs(inputs):
    for name, digest in inputs.items():
        path = Path(name)
        if (fingerprint(path) if path.exists() else None) != digest:
            raise ValueError("A test recording, reference or preference changed during comparison")


def compare(args):
    if not 1 <= args.threads <= 32:
        raise ValueError("Use between 1 and 32 CPU threads")
    if args.output.exists():
        raise FileExistsError("Choose a new output path to preserve earlier comparisons")
    binary = args.native.resolve(strict=True)
    profile = args.profile.resolve(strict=True)
    if not (profile / "data/models").is_dir():
        raise ValueError("Expected an isolated --profile with a data/models directory")
    # Exit the entire reference worker before loading the other runtime.
    # Large models may otherwise be mapped twice on memory-limited machines.
    with tempfile.TemporaryDirectory(prefix="caelum-compare-") as temp:
        env = os.environ.copy()
        for name in ("APPDATA", "LOCALAPPDATA", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "HF_HOME"):
            env[name] = temp
        for name in ("GROQ_API_KEY", "OPENAI_API_KEY"):
            env.pop(name, None)
        env.update(
            HF_HUB_OFFLINE="1",
            TRANSFORMERS_OFFLINE="1",
            HF_HUB_DISABLE_TELEMETRY="1",
            CUDA_VISIBLE_DEVICES="-1",
            OPENBLAS_NUM_THREADS="1",
            OMP_WAIT_POLICY="PASSIVE",
            KMP_BLOCKTIME="0",
        )
        reference_run = subprocess.run(
            [
                sys.executable,
                "-I",
                "-B",
                str(Path(__file__).resolve()),
                str(args.manifest.resolve(strict=True)),
                "--model",
                args.model,
                "--native",
                str(binary),
                "--profile",
                str(profile),
                "--reference-source",
                str(args.reference_source.resolve(strict=True)),
                "--threads",
                str(args.threads),
                "--output",
                str(args.output.resolve()),
                "--reference-worker",
            ],
            env=env,
            stdout=subprocess.PIPE,
            check=True,
        )
        # Validate the pipe, including baselines, before starting the Rust worker.
        baseline = json.loads(reference_run.stdout)
        fixtures = baseline["fixtures"]
        check_inputs(baseline["inputs"])
        if not fixtures or not all("baseline" in item for item in fixtures):
            raise ValueError("Incomplete reference results")
        native = subprocess.run(
            [
                str(binary),
                "--profile",
                str(profile),
                "benchmark",
                "-",
                "--compare",
                "--engine",
                "local",
                "--device",
                "cpu",
                "--threads",
                str(args.threads),
                "--model",
                args.model,
                "--repeat",
                "1",
                "--output",
                str(args.output.resolve()),
            ],
            input=json.dumps(fixtures, ensure_ascii=True).encode("ascii"),
            env=env,
            check=False,
        )
    check_inputs(baseline["inputs"])
    if not args.output.is_file():
        return native.returncode or 1
    report = json.loads(args.output.read_text(encoding="utf-8"))
    runs = report["runs"]
    if (
        len(runs) != len(fixtures)
        or report["engine"] != "local"
        or report["model"] != args.model
        or report["revision"] != baseline["revision"]
        or report["hardware"]["threads"] != args.threads
        or [r["fixture"] for r in runs] != [item["id"] for item in fixtures]
        or str(report["device"]).lower() != "cpu"
    ):
        raise ValueError("The native report does not match the requested test")
    changed = 0
    for run in runs:
        if run["http_calls"] or run["uploaded_audio_bytes"]:
            raise ValueError("Unexpected network activity")
        if run["error"]:
            print(run["fixture"], run["error_kind"])
            changed += 1
            continue
        comparison = run["comparison"]
        if not all(comparison[k]["identical"] for k in ("raw", "final")):
            changed += 1
            print(
                run["fixture"],
                "word count change",
                comparison["raw"]["word_count_delta"],
                "reference WER",
                comparison["raw"]["baseline_wer"],
                "native WER",
                run["raw_wer"],
                "same final words",
                comparison["final"]["same_words"],
            )
    print(f"{len(runs) - changed}/{len(runs)} exact raw and final results")
    return native.returncode or int(changed > 0)


def summary(report):
    """Keep local regressions visible even when total word errors decrease."""
    runs = report["runs"]
    result = {"count": len(runs), "failed": [r["fixture"] for r in runs if r["error"]]}
    for step in ("raw", "final"):
        scores = [(r["fixture"], r["comparison"][step]) for r in runs if not r["error"]]
        labelled = [score for _, score in scores if score["reference_words"] is not None]
        result[step] = {
            "identical": sum(score["identical"] for _, score in scores),
            "same_words": sum(score["same_words"] for _, score in scores),
            "labelled": len(labelled),
            "reference_words": sum(score["reference_words"] for score in labelled),
            "baseline_edits": sum(score["baseline_edits"] for score in labelled),
            "candidate_edits": sum(score["candidate_edits"] for score in labelled),
            "worse": [name for name, score in scores if score["wer_increased"]],
            "changed_words": [name for name, score in scores if not score["same_words"]],
            "changed_edges": [
                name
                for name, score in scores
                if not (score["same_first_word"] and score["same_last_word"])
            ],
            "repeated": [name for name, score in scores if score["repeated_baseline"]],
        }
    return result


def compare_catalog(args):
    catalog = Path(__file__).resolve().parents[1] / "python/caelum/model_catalog.json"
    ids = [entry["id"] for entry in json.loads(catalog.read_text(encoding="utf-8"))["models"]]
    if (
        not ids
        or len(set(ids)) != len(ids)
        or any(not re.fullmatch(r"[a-z0-9][a-z0-9.-]*", name) or name == "summary" for name in ids)
    ):
        raise ValueError("Invalid model catalog IDs")
    args.output.mkdir(parents=True, exist_ok=False)
    results = {}
    failed = False
    for model in ids:
        print(f"Comparing {model}", flush=True)
        output = args.output / f"{model}.json"
        # Mismatches are valid measurements. Preserve each report and finish
        # the series. A broken test setup, on the other hand, must fail early.
        status = compare(argparse.Namespace(**(vars(args) | {"model": model, "output": output})))
        results[model] = summary(json.loads(output.read_text(encoding="utf-8")))
        failed |= status != 0
    (args.output / "summary.json").write_text(
        json.dumps(results, indent=2) + "\n", encoding="utf-8"
    )
    return int(failed)


if __name__ == "__main__":
    options = arguments()
    if options.reference_worker:
        asyncio.run(reference(options))
    elif options.model == "all":
        sys.exit(compare_catalog(options))
    else:
        sys.exit(compare(options))
