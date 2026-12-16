"""GTK4 layer-shell helper. Its input channel never accepts transcripts or credentials."""

import json
import math
import os
import sys
import time
from collections import deque

STATES = {
    "model_downloading",
    "model_stalled",
    "model_loading",
    "model_ready",
    "model_failed",
    "hidden",
    "starting",
    "listening",
    "recording",
    "processing",
    "loading",
    "missing_model",
    "success_fallback_online",
    "success_fallback_local",
    "refining",
    "success",
    "unrefined",
    "error",
    "no_speech",
    "empty_result",
    "copied",
    "ready_to_copy",
    "cancelled",
}
PILL_WIDTH = 144
LABELS = {
    "starting": "Starting…",
    "loading": "Transcribing",
    "processing": "Transcribing",
    "refining": "Transcribing",
}


def presentation(kind):
    """Only active dictation belongs on the native recording pill."""
    if kind not in STATES:
        raise ValueError("Unknown pill state")
    capture = kind in ("listening", "recording")
    return {"visible": capture or kind in LABELS, "capture": capture}


class PillFade:
    """An interruptible fade; repeated status messages never restart it."""

    def __init__(self, reduced_motion=False):
        self.duration = 0 if reduced_motion else 0.16
        self.started = 0.0
        self.initial = 0.0
        self.target = 0.0

    def opacity(self, now):
        progress = min(1.0, max(0.0, (now - self.started) / self.duration)) if self.duration else 1.0
        return self.initial + (self.target - self.initial) * progress

    def move(self, visible, now):
        target = float(visible)
        if target != self.target:
            self.initial = self.opacity(now)
            self.started = now
            self.target = target


def run(high_contrast=False):
    import gi

    gi.require_version("Gtk", "4.0")
    gi.require_version("Gdk", "4.0")
    gi.require_version("Gtk4LayerShell", "1.0")
    import cairo
    from gi.repository import Gdk, GLib, Gtk
    from gi.repository import Gtk4LayerShell as Layer

    Gtk.init()
    if not Layer.is_supported():
        raise RuntimeError("Native Wayland layer-shell unavailable; refusing an ordinary window")
    if "--check" in sys.argv:
        print("supported")
        return
    settings = Gtk.Settings.get_default()
    reduced_motion = not settings.get_property("gtk-enable-animations")
    loop = GLib.MainLoop()
    win = Gtk.Window()
    win.set_decorated(False)
    win.set_resizable(False)
    win.set_default_size(PILL_WIDTH + 16, 52)
    win.set_focusable(False)
    Layer.init_for_window(win)
    Layer.set_namespace(win, "caelum-recording-pill")
    Layer.set_layer(win, Layer.Layer.OVERLAY)
    Layer.set_keyboard_mode(win, Layer.KeyboardMode.NONE)
    Layer.set_exclusive_zone(win, 0)
    Layer.set_anchor(win, Layer.Edge.BOTTOM, True)
    Layer.set_margin(win, Layer.Edge.BOTTOM, 16)  # capsule starts 8px inside: 24px clearance
    css = Gtk.CssProvider()
    css.load_from_data(b"window { background: transparent; box-shadow: none; }")
    Gtk.StyleContext.add_provider_for_display(Gdk.Display.get_default(), css, 800)
    area = Gtk.DrawingArea()
    area.set_content_width(PILL_WIDTH + 16)
    area.set_content_height(52)
    area.set_focusable(False)
    win.set_child(area)
    win.connect("realize", lambda w: w.get_surface().set_input_region(cairo.Region()))
    state = {
        "state": "hidden",
        "session_id": "",
        "sequence": -1,
        "level": 0,
        "elapsed_ms": 0,
        "history": [0] * 17,
        "error_code": "",
    }
    tick = 0
    fade = PillFade(reduced_motion)
    display_state = dict(state)
    input_buffer = bytearray()
    retired_sessions = deque(maxlen=128)

    def monitor(name):
        monitors = Gdk.Display.get_default().get_monitors()
        for i in range(monitors.get_n_items()):
            item = monitors.get_item(i)
            if item.get_connector() == name:
                return item
        return monitors.get_item(0) if monitors.get_n_items() else None

    def rounded(cr, x, y, width, height, radius):
        cr.new_sub_path()
        for cx, cy, start in (
            (x + width - radius, y + radius, -90),
            (x + width - radius, y + height - radius, 0),
            (x + radius, y + height - radius, 90),
            (x + radius, y + radius, 180),
        ):
            cr.arc(cx, cy, radius, math.radians(start), math.radians(start + 90))
        cr.close_path()

    def draw(widget, cr, width, height):
        kind = display_state["state"]
        layout = presentation(kind)
        if not layout["visible"]:
            return
        now = time.monotonic()
        alpha = fade.opacity(now)
        cr.push_group()
        x, y = (width - PILL_WIDTH) / 2, (height - 36) / 2
        rounded(cr, x, y, PILL_WIDTH, 36, 18)
        cr.set_source_rgb(0.094, 0.094, 0.106)  # #18181b
        cr.fill_preserve()
        cr.set_source_rgb(*( (0.6, 0.6, 0.65) if high_contrast else (0.149, 0.149, 0.169)))
        cr.set_line_width(1)
        cr.stroke()
        cr.set_line_cap(cairo.LINE_CAP_ROUND)
        cr.set_source_rgb(0.929, 0.929, 0.937)
        cy = height / 2
        if layout["capture"]:
            history = display_state["history"]
            cr.set_line_width(2)
            for i, level in enumerate(history):
                envelope = 0.4 + 0.6 * math.sin(math.pi * (i + 0.5) / len(history))
                bar = 3 + 21 * level * envelope
                bx = width / 2 + (i - (len(history) - 1) / 2) * 5
                cr.move_to(bx, cy - bar / 2 + 1)
                cr.line_to(bx, cy + bar / 2 - 1)
                cr.stroke()
        else:
            label = LABELS[kind]
            cr.select_font_face("Inter", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_NORMAL)
            cr.set_font_size(13)
            cx = (width - cr.text_extents(label).width - 22) / 2 + 6
            angle = 0 if reduced_motion else (now % 1.2) / 1.2 * math.tau
            cr.set_line_width(1.6)
            cr.arc(cx, cy, 6, angle, angle + math.pi * 1.45)
            cr.stroke()
            cr.move_to(cx + 16, cy + 4.5)
            cr.show_text(label)
        cr.pop_group_to_source()
        cr.paint_with_alpha(alpha)

    def frame():
        nonlocal tick
        now = time.monotonic()
        if not fade.target and fade.opacity(now) <= 0:
            win.set_visible(False)
            tick = 0
            return False
        area.queue_draw()
        return True

    def receive(message):
        nonlocal tick
        if set(message) - {
            "session_id",
            "sequence",
            "state",
            "elapsed_ms",
            "level",
            "history",
            "output",
            "error_code",
        }:
            return
        if message.get("state") not in STATES or not isinstance(message.get("session_id"), str):
            return
        if not isinstance(message.get("sequence"), int) or message["sequence"] < 0:
            return
        if "history" in message and (
            not isinstance(message["history"], list)
            or len(message["history"]) != 17
            or any(
                not isinstance(v, (int, float)) or not math.isfinite(v) or not 0 <= v <= 1
                for v in message["history"]
            )
        ):
            return
        if "elapsed_ms" in message and (
            not isinstance(message["elapsed_ms"], (int, float))
            or not math.isfinite(message["elapsed_ms"])
            or message["elapsed_ms"] < 0
        ):
            return
        if (
            message.get("session_id") == state["session_id"]
            and message.get("sequence", -1) <= state["sequence"]
        ):
            return
        previous = state["state"]
        new_session = message["session_id"] != state["session_id"]
        if new_session:
            if message["session_id"] in retired_sessions:
                return
            retired_sessions.append(state["session_id"])
        state.update(message)
        layout = presentation(state["state"])
        if not layout["visible"]:
            fade.move(False, time.monotonic())
            return
        if previous != state["state"] or new_session:
            if new_session or not win.get_visible():
                Layer.set_monitor(win, monitor(message.get("output", "")))
            name = "Microphone active" if layout["capture"] else LABELS[state["state"]]
            area.update_property([Gtk.AccessibleProperty.LABEL], [name])
            if hasattr(area, "announce") and previous not in ("listening", "recording"):
                area.announce(name, Gtk.AccessibleAnnouncementPriority.MEDIUM)
            fade.move(True, time.monotonic())
        display_state.update(state)
        win.set_visible(True)  # no present(), activation, or keyboard focus
        if not tick:
            tick = GLib.timeout_add(16, frame)

    def stdin_ready(fd, condition):
        if condition & GLib.IO_HUP:
            loop.quit()
            return False
        chunk = os.read(fd, 65536)
        if not chunk:
            loop.quit()
            return False
        input_buffer.extend(chunk)
        if len(input_buffer) > 131072:
            loop.quit()
            return False
        while b"\n" in input_buffer:
            line, _, rest = input_buffer.partition(b"\n")
            input_buffer[:] = rest
            try:
                receive(json.loads(line))
            except (ValueError, TypeError, KeyError):
                continue
        return True

    area.set_draw_func(draw)
    GLib.io_add_watch(sys.stdin.fileno(), GLib.IO_IN | GLib.IO_HUP, stdin_ready)
    # Warm GTK's renderer before accepting hotkeys; leave no mapped surface at idle.
    warm_frames = 0

    def warmed(widget, frame_clock):
        nonlocal warm_frames
        warm_frames += 1
        if warm_frames >= 3:
            win.set_visible(False)
            win.set_opacity(1)
            print("ready", flush=True)
            return False
        return True

    win.set_opacity(0)
    area.add_tick_callback(warmed)
    win.set_visible(True)
    loop.run()
    win.destroy()


if __name__ == "__main__":
    run(high_contrast="--high-contrast" in sys.argv)
