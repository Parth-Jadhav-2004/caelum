"""Rebuild the fixed 73-speaker test set from local, verified OpenSLR archives.

Run in the reference checkout's locked whisper environment. No downloads.
The WAVs are uncompressed mono PCM at the source sample rate. Clip selection
was fixed before comparing models. The smaller set uses the first 16 clips.
"""

import argparse
import hashlib
import io
import json
import tarfile
import tempfile
import wave
from pathlib import Path

ARCHIVES = {
    "test-clean": "39fde525e59672dc6d1551919b1478f724438a95aa55f874b576be21967e6c23",
    "test-other": "d09c181bba5cf717b3dee7d4d592af11a3ee3a09e08ae025c5506f6ebe961c29",
}
SELECTION = Path(__file__).resolve().parents[1] / "native/tests/fixtures/librispeech.json"
SOURCE = """Vassil Panayotov, Guoguo Chen, Daniel Povey and Sanjeev Khudanpur,
LibriSpeech ASR corpus, ICASSP 2015. https://www.openslr.org/12/
CC BY 4.0 https://creativecommons.org/licenses/by/4.0/

One English audiobook excerpt per speaker from test-clean and test-other.
The original FLAC audio was decoded to PCM16 WAV without resampling.
The reference words are unchanged. Original IDs are in manifest.json.
"""


def pcm16_wav(data):
    import av

    result = io.BytesIO()
    with av.open(io.BytesIO(data), format="flac") as source, wave.open(result, "wb") as output:
        output.setparams((1, 2, 16000, 0, "NONE", "not compressed"))
        for frame in source.decode(audio=0):
            if (
                frame.sample_rate != 16000
                or frame.format.name != "s16"
                or frame.layout.nb_channels != 1
            ):
                raise ValueError("Expected the original mono 16 kHz, 16-bit recordings")
            output.writeframesraw(frame.to_ndarray().astype("<i2", copy=False).tobytes())
    return result.getvalue()


def extract(archives, output, selected):
    references = {}
    for split, expected in ARCHIVES.items():
        filename = archives / f"{split}.tar.gz"
        with filename.open("rb") as stream:
            if hashlib.file_digest(stream, "sha256").hexdigest() != expected:
                raise ValueError(f"Wrong SHA-256 for {filename.name}")
        # Read only regular members of the verified archive. No archive path
        # is used as an output path.
        with tarfile.open(filename, "r|gz") as archive:
            for entry in archive:
                if not entry.isfile():
                    continue
                if entry.name.endswith(".trans.txt"):
                    for line in archive.extractfile(entry).read().decode("utf-8").splitlines():
                        clip, _, text = line.partition(" ")
                        key = f"{split}-{clip}"
                        if key in selected:
                            references[key] = text.strip()
                elif entry.name.endswith(".flac"):
                    key = f"{split}-{Path(entry.name).stem}"
                    if key not in selected:
                        continue
                    audio = pcm16_wav(archive.extractfile(entry).read())
                    if hashlib.sha256(audio).hexdigest() != selected[key]:
                        raise ValueError(f"Unexpected PCM or WAV encoding for {key}")
                    (output / f"{key}.wav").write_bytes(audio)
    manifest = []
    for key in selected:
        if not (output / f"{key}.wav").is_file() or not references.get(key):
            raise ValueError(f"Missing audio or reference for {key}")
        ref = f"{key}.txt"
        (output / ref).write_text(references[key] + "\n", encoding="utf-8", newline="\n")
        manifest.append({"id": key, "audio": f"{key}.wav", "reference": ref})
    return manifest


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "archives", type=Path, help="Directory with test-clean and test-other .tar.gz"
    )
    parser.add_argument("output", type=Path, help="New directory for public WAVs and references")
    args = parser.parse_args()
    if args.output.exists():
        parser.error("Choose a new output directory")
    args.output.parent.mkdir(parents=True, exist_ok=True)
    selected = json.loads(SELECTION.read_text(encoding="utf-8"))
    if len(selected) != 73 or len({key.split("-")[2] for key in selected}) != 73:
        raise ValueError("The fixture list must contain one clip for each of 73 speakers")
    with tempfile.TemporaryDirectory(dir=args.output.parent) as temp:
        stage = Path(temp) / "corpus"
        stage.mkdir()
        manifest = extract(args.archives, stage, selected)
        for name, rows in [("manifest", manifest), ("quick", manifest[:16])]:
            (stage / f"{name}.json").write_text(json.dumps(rows, indent=2) + "\n", encoding="utf-8")
        (stage / "SOURCE.md").write_text(SOURCE, encoding="utf-8")
        stage.rename(args.output)
    print(f"Prepared {len(manifest)} verified WAVs in {args.output}")


if __name__ == "__main__":
    main()
