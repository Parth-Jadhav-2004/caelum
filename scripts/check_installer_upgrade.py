"""Verify disposable RC1 settings and history survive installing RC2 in place."""

import sys
from pathlib import Path

from caelum.config import Config, load, save
from caelum.history import History
from caelum import windows_desktop, windows_input

identifier = "rc1-install-upgrade"
sample = "Disposable Windows upgrade verification"
history = History()
if sys.argv[1] == "seed":
    config = Config()
    config.app.high_contrast = True
    config.desktop.retention_days = 19
    save(config)
    history.record(identifier, sample, {}, config, False, False)
    assert history.read(sample)[0]["id"] == identifier
else:
    config = load()
    assert config.app.high_contrast and config.desktop.retention_days == 19
    rows = history.read(sample)
    assert len(rows) == 1 and rows[0]["id"] == identifier and rows[0]["final_transcript"] == sample
    for module in (windows_desktop, windows_input):
        installed = Path(module.__file__)
        source = Path(__file__).resolve().parents[1] / "python" / "caelum" / installed.name
        assert installed.read_text(encoding="utf-8") == source.read_text(encoding="utf-8"), installed.name
    print("RC2 installed modules verified. RC1 settings and history preserved.")
