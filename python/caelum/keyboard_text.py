"""Text that can be typed without sending a command or moving focus."""


def can_type_text(text):
    # A window without an accessible field can be a terminal. Never synthesize Return.
    return bool(text) and all(
        ord(ch) >= 0x20 and not 0x7F <= ord(ch) <= 0x9F
        and not 0xD800 <= ord(ch) <= 0xDFFF and ch not in ("\u2028", "\u2029")
        for ch in text
    )
