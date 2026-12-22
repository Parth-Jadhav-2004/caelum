"""The offline comparison harness must preserve failures without recording speech."""

import argparse
import importlib.util
import json
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location(
    "compare_native", ROOT / "scripts/compare-native-accuracy.py"
)
accuracy = importlib.util.module_from_spec(spec)
spec.loader.exec_module(accuracy)


def score(before=0, after=0, **extra):
    return {
        "identical": before == after,
        "same_words": before == after,
        "reference_words": 10,
        "baseline_edits": before,
        "candidate_edits": after,
        "wer_increased": after > before,
        "same_first_word": True,
        "same_last_word": True,
        "repeated_baseline": False,
        **extra,
    }


def run(name, raw, final=None):
    return {
        "fixture": name,
        "error": False,
        "comparison": {"raw": raw, "final": final or raw},
    }


def test_summary_keeps_a_lost_ending_even_when_total_word_error_falls():
    rows = [
        run("improved", score(4, 0)),
        run("truncated", score(0, 1, same_last_word=False), score()),
        run("punctuation", score(identical=False)),
        run("repeated", score(0, 1, repeated_baseline=True)),
        run("unlabelled", score(reference_words=None, baseline_edits=None, candidate_edits=None)),
        {"fixture": "failed", "error": True},
    ]
    raw = accuracy.summary({"runs": rows})
    assert raw["failed"] == ["failed"]
    assert raw["raw"]["reference_words"] == 40
    assert raw["raw"]["baseline_edits"] == 4
    assert raw["raw"]["candidate_edits"] == 2
    assert raw["raw"]["worse"] == ["truncated", "repeated"]
    assert raw["raw"]["changed_edges"] == ["truncated"]
    assert raw["raw"]["repeated"] == ["repeated"]
    assert raw["raw"]["same_words"] == 2
    assert raw["raw"]["identical"] == 1
    assert raw["final"]["changed_edges"] == []


def test_catalog_finishes_each_pair_and_never_replaces_prior_results(tmp_path, monkeypatch):
    args = argparse.Namespace(output=tmp_path / "output", model="all")
    checked = []

    def compare(options):
        checked.append(options.model)
        changed = len(checked) == 1
        report = {"runs": [run("example", score(0, int(changed)))]}
        options.output.write_text(json.dumps(report), encoding="utf-8")
        return int(changed)

    monkeypatch.setattr(accuracy, "compare", compare)
    assert accuracy.compare_catalog(args) == 1
    catalog = json.loads((ROOT / "native/assets/model_catalog.json").read_text(encoding="utf-8"))
    assert checked == [model["id"] for model in catalog["models"]]
    report = json.loads((args.output / "summary.json").read_text(encoding="utf-8"))
    assert list(report) == checked
    assert report[checked[0]]["raw"]["worse"] == ["example"]
    with pytest.raises(FileExistsError):
        accuracy.compare_catalog(args)


def test_compare_rejects_changed_or_missing_test_inputs(tmp_path):
    path = tmp_path / "fixture.wav"
    path.write_bytes(b"original")
    digests = {str(path): accuracy.fingerprint(path)}
    accuracy.check_inputs(digests)
    path.write_bytes(b"other")
    with pytest.raises(ValueError):
        accuracy.check_inputs(digests)
    path.unlink()
    with pytest.raises(ValueError):
        accuracy.check_inputs(digests)
