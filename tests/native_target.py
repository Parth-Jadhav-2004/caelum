"""Disposable native text field used only by the opt-in insertion integration check."""

import gi

gi.require_version("Gtk", "4.0")
from gi.repository import GLib, Gtk  # noqa: E402

Gtk.init()
loop = GLib.MainLoop()
window = Gtk.Window(title="Caelum insertion self-test")
entry = Gtk.TextView()
buffer = entry.get_buffer()
buffer.set_text("[]")
buffer.place_cursor(buffer.get_iter_at_offset(1))
window.set_child(entry)
window.set_default_size(400, 80)
window.connect("close-request", lambda *_: loop.quit())
buffer.connect(
    "changed",
    lambda widget: (
        print("visible-match", flush=True)
        if widget.get_text(*widget.get_bounds(), False) == (
            "[1. Going on a motorcycle ride\n2. Cleaning the bike\n3. Riding back home]"
        )
        else None
    ),
)
window.present()
entry.grab_focus()
print("ready", flush=True)
loop.run()
