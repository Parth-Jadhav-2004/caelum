"""Text that can be typed without sending a command or moving focus."""


_TERMINAL_SEPARATORS = str.maketrans(
    {character: " " for character in "\r\n\t\v\f\x1c\x1d\x1e\x85\u2028\u2029"}
)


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


def terminal_paste_text(text):
    """Flatten submission separators and reject other controls before a terminal paste."""
    flattened = text.replace("\r\n", "\n").translate(_TERMINAL_SEPARATORS)
    return flattened if can_type_text(flattened) else None
