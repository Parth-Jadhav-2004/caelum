"""Overlay presentation can be checked without mapping a Wayland surface."""
import pytest
from caelum.hud import LABELS, STATES, PillFade, presentation


def test_pill_only_shows_active_dictation():
    active = {"starting", "listening", "recording", "loading", "processing", "refining"}
    assert {state for state in STATES if presentation(state)["visible"]} == active
    assert LABELS["starting"] == "Starting…"
    assert LABELS["processing"] == LABELS["refining"] == "Transcribing"
    assert {state for state in active if presentation(state)["capture"]} == {"listening", "recording"}
    assert set(LABELS) == active - {"listening", "recording"}


def test_fade_finishes_in_160ms_and_repeated_updates_do_not_restart_it():
    fade = PillFade()
    assert fade.opacity(0) == 0
    fade.move(True, 1)
    assert fade.opacity(1.08) == pytest.approx(0.5)
    fade.move(True, 1.08)
    assert fade.opacity(1.16) == pytest.approx(1)
    fade.move(False, 2)
    assert fade.opacity(2.08) == pytest.approx(0.5)
    fade.move(False, 2.08)
    assert fade.opacity(2.17) == 0


def test_fade_reverses_from_current_opacity_and_reduced_motion_is_instant():
    fade = PillFade()
    fade.move(True, 1)
    fade.move(False, 1.08)
    assert fade.opacity(1.08) == pytest.approx(0.5)
    assert fade.opacity(1.16) == pytest.approx(0.25)
    fade.move(True, 1.16)
    assert fade.opacity(1.16) == pytest.approx(0.25)
    assert fade.opacity(1.33) == 1
    reduced = PillFade(reduced_motion=True)
    reduced.move(True, 1)
    assert reduced.opacity(1) == 1
    reduced.move(False, 1)
    assert reduced.opacity(1) == 0
