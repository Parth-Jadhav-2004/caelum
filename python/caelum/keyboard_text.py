"""Text that can be typed without sending a command or moving focus."""


def can_type_text(text):
    # A window without an accessible field can be a terminal. Never synthesize Return.
    return bool(text) and all(
        ord(ch) >= 0x20 and not 0x7F <= ord(ch) <= 0x9F
        and not 0xD800 <= ord(ch) <= 0xDFFF and ch not in ("\u2028", "\u2029")
        for ch in text
    )


def formatted_text(text):
    """Only paste printable text with layout. Never forward embedded terminal controls."""
    if not text.strip() or ("\n" not in text and "\t" not in text):
        return False
    printable = text.replace("\r\n", " ").replace("\n", " ").replace("\t", " ")
    return can_type_text(printable)
