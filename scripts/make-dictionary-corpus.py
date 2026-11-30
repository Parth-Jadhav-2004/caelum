"""Generate the synthetic Dictionary A/B corpus with eSpeak NG and ffmpeg."""
import json
import subprocess
import sys
from pathlib import Path

# id, spoken text, intended output, exact literals, unwanted hint substitutions
FIXTURES = [
    ("name", "Please send this to Kay lum.", "Please send this to Caelum.", ["Caelum"], []),
    ("identifier", "We use pie torch.", "We use PyTorch.", ["PyTorch"], []),
    ("ordinary", "Please close the window.", "Please close the window.", [], ["Caelum", "PyTorch"]),
    ("near-miss", "They lit a pine torch.", "They lit a pine torch.", [], ["PyTorch"]),
    ("code-prose", "I read the pie torch code yesterday.", "I read the PyTorch code yesterday.",
     ["PyTorch"], []),
    ("code-layout", "If ready colon. New line. Indent. Return count plus one.",
     "if ready:\n    return count + 1", ["if ready:", "\n    return count + 1"], []),
]


def main(directory):
    directory.mkdir(parents=True, exist_ok=True)
    manifest = []
    for name, speech, reference, expected, unexpected in FIXTURES:
        sample = subprocess.check_output(["espeak-ng", "-v", "en-us", "-s", "155", "--stdout", speech])
        subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-i", "pipe:0", "-ar", "16000",
                        "-ac", "1", "-c:a", "pcm_s16le", str(directory / f"{name}.wav")],
                       input=sample, check=True)
        (directory / f"{name}.txt").write_text(reference)
        manifest.append(dict(id=name, audio=f"{name}.wav", reference=f"{name}.txt",
                             expected=expected, unexpected=unexpected))
    (directory / "manifest.json").write_text(json.dumps(manifest, indent=2))


if __name__ == "__main__":
    main(Path(sys.argv[1]))
