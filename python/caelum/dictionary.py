"""Literal, single-pass replacements shared by delivery and the correction preview."""

import re


def replace_phrases(text, replacements, *, preview_key=None):
    if not replacements:
        return text, 0
    keys = sorted(replacements, key=len, reverse=True)
    pattern = r"(?<!\w)(?:" + "|".join(f"({re.escape(key)})" for key in keys) + r")(?!\w)"
    parts = []
    end = count = 0
    inserted_text = False
    for match in re.finditer(pattern, text, flags=re.I):
        # Capture indices preserve Python's Unicode re.I semantics (e.g. İ and i).
        key = keys[match.lastindex - 1]
        value = replacements[key]
        count += key == preview_key
        before = text[end:match.start()]
        end = match.end()
        if value:
            inserted_text = True
        else:
            # Remove a separator belonging to the deleted word. Leave surrounding
            # indentation, line breaks and literal replacement values intact.
            if end == len(text) or text[end] in ",.!?;:":
                if before:
                    before = before.removesuffix(" ")
                elif parts and text[match.start() - 1] == " ":
                    # Consecutive deletions can leave the separator in an earlier span.
                    parts[-1] = parts[-1].removesuffix(" ")
            elif text[end] == " " and (not match.start() or text[match.start() - 1] == " "):
                end += 1
        if before:
            parts.append(before)
        if value:
            parts.append(value)
    if end == 0:
        return text, 0
    parts.append(text[end:])
    result = "".join(parts)
    if not inserted_text and not result.strip():
        result = ""
    return result, count
