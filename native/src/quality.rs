//! Conservative formatting and literal correction rules. A failed validation
//! always leaves the original words available to the caller.
use fancy_regex::Regex as Look;
use regex::Regex;
use unicase::UniCase;

#[path = "quality/alignment.rs"]
mod alignment;
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

#[cfg(test)]
mod compatibility;

pub const PROMPT: &str = include_str!("cleanup-prompt.txt");

macro_rules! re {
    ($p:literal) => {{
        static PATTERN: LazyLock<Regex> = LazyLock::new(|| Regex::new($p).unwrap());
        &*PATTERN
    }};
}
macro_rules! look {
    ($p:literal) => {{
        static PATTERN: LazyLock<Look> = LazyLock::new(|| Look::new($p).unwrap());
        &*PATTERN
    }};
}

/// A stable longest-first match resolves ties in the order entered by the user.
/// Case variants can match the same spoken words but spell them differently.
pub type Rules = indexmap::IndexMap<String, String>;
// Python's re.IGNORECASE also matches dotted and dotless I. Unicode simple
// case folding alone misses them. Keep dictionary and prompt matching aligned.
pub(crate) fn insensitive_literal(value: &str) -> String {
    regex::escape(value).replace(['i', 'I', 'İ', 'ı'], "[iİı]")
}

pub fn replace(text: &str, rules: &Rules, preview: Option<&str>) -> (String, usize) {
    if rules.is_empty() {
        return (text.into(), 0);
    }
    let mut keys: Vec<_> = rules.keys().filter(|k| !k.trim().is_empty()).collect();
    keys.sort_by_key(|k| std::cmp::Reverse(k.chars().count()));
    if keys.is_empty() {
        return (text.into(), 0);
    }
    let alternatives = keys
        .iter()
        .map(|k| format!("({})", insensitive_literal(k)))
        .collect::<Vec<_>>()
        .join("|");
    let Ok(pattern) = Look::new(&format!(
        r"(?i)(?<![\p{{L}}\p{{N}}_])(?:{alternatives})(?![\p{{L}}\p{{N}}_])"
    )) else {
        return (text.into(), 0);
    };
    let (mut end, mut count, mut inserted) = (0, 0, false);
    let mut out = String::with_capacity(text.len());
    for m in pattern.captures_iter(text) {
        let Ok(m) = m else { return (text.into(), 0) };
        let span = m.get(0).unwrap();
        let key = keys[(1..m.len()).find(|&i| m.get(i).is_some()).unwrap() - 1];
        let value = &rules[key];
        if preview == Some(key) {
            count += 1;
        }
        let before = &text[end.min(span.start())..span.start()];
        out.push_str(before);
        end = span.end();
        if value.is_empty() {
            let suffix = &text[end..];
            let space_before = text[..span.start()].ends_with(' ');
            if suffix.is_empty() || suffix.starts_with([',', '.', '!', '?', ';', ':']) {
                if out.ends_with(' ') && (!before.is_empty() || space_before) {
                    out.pop();
                }
            } else if suffix.starts_with(' ') && (span.start() == 0 || space_before) {
                end += 1;
            }
        } else {
            inserted = true;
            out.push_str(value);
        }
    }
    out.push_str(&text[end..]);
    if end > 0 && !inserted && out.trim().is_empty() {
        out.clear();
    }
    (out, count)
}

fn english(language: &str) -> bool {
    matches!(
        language
            .split(['_', '-'])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str(),
        "en" | "english" | "" | "auto"
    )
}
pub fn commands(text: &str, language: &str) -> String {
    if !english(language) {
        return text.into();
    }
    let pattern = look!(
        r"(?i)(?:^|(?<=\n)|(?<=[,.;:!?])(?=[ \t]))[ \t]*(new line|new paragraph|bullet point)[ \t]*(?:[,.;:!?]+(?=[ \t\n]|$)\n?|\n|$)"
    );
    let (mut out, mut end) = (String::new(), 0);
    for m in pattern.captures_iter(text) {
        let Ok(m) = m else { return text.into() };
        let span = m.get(0).unwrap();
        let mut before = text[end..span.start()].trim_end_matches([' ', '\t', ',', ';']);
        if end > 0 {
            before = before.trim_start_matches([' ', '\t']);
        }
        if m[1].eq_ignore_ascii_case("bullet point") {
            out.push_str(before);
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str("- ");
        } else {
            out.push_str(before.strip_suffix('\n').unwrap_or(before));
            out.push_str(if m[1].eq_ignore_ascii_case("new line") {
                "\n"
            } else {
                "\n\n"
            });
        }
        end = span.end();
    }
    if end == 0 {
        return text.into();
    }
    out.push_str(text[end..].trim_start_matches([' ', '\t']));
    out
}

const ORDINALS: [&str; 10] = [
    "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth",
];
const CARDINALS: [&str; 10] = [
    "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
];
const NUMERIC: [&str; 10] = [
    "1st", "2nd", "3rd", "4th", "5th", "6th", "7th", "8th", "9th", "10th",
];
fn ordinal(word: &str) -> usize {
    (0..10)
        .find(|&i| ORDINALS[i].eq_ignore_ascii_case(word) || NUMERIC[i].eq_ignore_ascii_case(word))
        .map_or(0, |n| n + 1)
}
fn item_case(item: &str) -> String {
    if re!(r"^[a-z]+(?:\s|$)").is_match(item) {
        format!("{}{}", item[..1].to_uppercase(), &item[1..])
    } else {
        item.into()
    }
}

#[derive(Clone, Copy)]
struct Cue {
    start: usize,
    end: usize,
    number: usize,
    point: bool,
    link: bool,
}
fn cues(text: &str, points: bool) -> Vec<Cue> {
    static PATTERNS: LazyLock<[Look; 2]> = LazyLock::new(|| {
        let numbers = format!("({}|{})", ORDINALS.join("|"), NUMERIC.join("|"));
        let prefix = r"(?i)(?<![^\s,;:.])(?:(?:and|then)\s+)?";
        let end = r"(?:[,:;.](?=\s|$))?[ \t]*";
        [
            Look::new(&format!(r"{prefix}{numbers}(?=[\s,:;.]|$){end}")).unwrap(),
            Look::new(&format!(r"{prefix}(?:the\s+)?{numbers}(?=[\s,:;.]|$)(?:\s+(?:(point)(?=\s+(?:is|was)\b|[,;:]|\.(?=\s|$))|one(?=[,;:]?\s+(?:is|was|I|we|you|the first point)\b)))?(?:\s+(is|was)\b)?{end}")).unwrap()
        ]
    });
    let fractions: HashSet<_> = look!(r"(?i)\b(?:an?|one)\s+(\w+)(?=\s+of\b)")
        .captures_iter(text)
        .flatten()
        .map(|c| c.get(1).unwrap().start())
        .collect();
    PATTERNS[points as usize]
        .captures_iter(text)
        .flatten()
        .filter_map(|m| {
            if fractions.contains(&m.get(1)?.start()) {
                return None;
            }
            let span = m.get(0)?;
            Some(Cue {
                start: span.start(),
                end: span.end(),
                number: ordinal(&m[1]),
                point: points && m.get(2).is_some(),
                link: points && m.get(3).is_some(),
            })
        })
        .collect()
}
fn lead_in() -> &'static Regex {
    re!(r"(?i)\b(?:so(?:[, ]+let['’]s say)?|let['’]s say)[, ]*$")
}
fn literal() -> &'static Regex {
    re!(r"(?i)^(?:aid|thing|guess|hand|place|grade|quarter|degree|time|avenue)\b")
}

pub fn spoken_list(text: &str, language: &str) -> String {
    if !english(language) {
        return text.into();
    }
    if text.contains(['\r', '\n']) {
        let mut result = String::new();
        for line in text.split_inclusive(['\n', '\r']) {
            let content = line.trim_end_matches(['\r', '\n']);
            if !content.is_empty() {
                if !re!(r"(?i)\bbullet points\b").is_match(content) {
                    return text.into();
                }
                let Some(formatted) = one_list(content) else {
                    return text.into();
                };
                result.push_str(&formatted);
            }
            result.push_str(&line[content.len()..]);
        }
        return result;
    }
    one_list(text).unwrap_or_else(|| text.into())
}
fn one_list(text: &str) -> Option<String> {
    let heading=re!(r"(?i)^(?:(?:if )?(?:I want to|I would like to|I['’]d like to) (?:make|create) a )?((?:shopping|grocery|to[- ]do) list|steps|tasks)[\s,:;.]+(?:then[\s,:;.]+)?").captures(text);
    let mut title = heading
        .as_ref()
        .map(|m| format!("{}{}", m[1][..1].to_uppercase(), m[1][1..].to_lowercase()))
        .unwrap_or_default();
    let mut body = &text[heading.as_ref().map_or(0, |m| m.get(0).unwrap().end())..];
    let mut bullets = false;
    let mut points = false;
    let mut intro = "";
    if heading.is_none()
        && let Some(mention) = re!(r"(?i)\bbullet points\b").find(text)
        && let Some(first) = cues(text, true)
            .into_iter()
            .find(|c| c.start >= mention.end())
        && first.number == 1
    {
        let opening = text[..first.start].trim_end();
        let transition = lead_in().find(opening);
        if !opening[mention.end()..]
            .trim_matches([' ', ',', ':', ';', '.'])
            .is_empty()
            && transition.is_none()
            && !opening.ends_with([',', ':', ';', '.'])
        {
            return None;
        }
        title = opening[..transition.map_or(opening.len(), |m| m.start())]
            .trim_end_matches([' ', ',', ':', ';', '.'])
            .into();
        body = &text[first.start..];
        bullets = true;
    }
    if !bullets && body.to_ascii_lowercase().contains("point") {
        for cue in cues(body, true) {
            if !cue.point || cue.number != 1 {
                continue;
            }
            let before = body[..cue.start].trim_end();
            if before.is_empty()
                || heading.is_none()
                    && (before.ends_with(['.', ',', ':', ';', '!', '?'])
                        || lead_in().is_match(before))
            {
                intro = before;
                body = &body[cue.start..];
                points = true;
                break;
            }
        }
    }
    let shopping = matches!(title.as_str(), "Shopping list" | "Grocery list");
    if shopping
        && heading.as_ref().is_some_and(|m| m[0].contains(':'))
        && re!(r"(?i)^(?:[a-z]+,\s*){2,}[a-z]+,?\s+and\s+[a-z]+\.?$").is_match(body)
    {
        let rows = re!(r"(?i),\s*(?:and\s+)?|\s+and\s+")
            .split(body.trim_end_matches('.'))
            .map(|s| format!("- {}", item_case(s)))
            .collect::<Vec<_>>();
        return Some(format!("{title}:\n\n{}", rows.join("\n")));
    }
    let mut marks = cues(body, points || bullets);
    if marks.first()?.start != 0 {
        return None;
    }
    if bullets && marks.len() > 1 && marks[0].end == marks[1].start && marks[1].number == 1 {
        marks.remove(0);
    }
    if marks.len() < (if !title.is_empty() || points { 2 } else { 3 })
        || marks.iter().enumerate().any(|(i, m)| m.number != i + 1)
    {
        return None;
    }
    if marks.len() == 10
        && look!(r"(?i)(?<![^\s,;:.])(?:eleventh|11th)(?=[\s,:;.]|$)(?!\s+of\b)")
            .is_match(&body[marks.last()?.end..])
            .unwrap_or(true)
    {
        return None;
    }
    let mut rows = Vec::new();
    let mut closing = String::new();
    for (i, mark) in marks.iter().enumerate() {
        if i > 0 && points && !mark.point {
            let before = body[..mark.start].trim_end();
            if re!(r"(?i)\b(?:january|february|march|april|may|june|july|august|september|october|november|december)$").is_match(before){return None}
            let boundary = mark.link
                && (marks.len() >= 3
                    || body[mark.start..].starts_with(char::is_uppercase)
                    || lead_in().is_match(intro));
            if !before.ends_with(['.', ',', ':', ';', '!', '?']) && !boundary {
                return None;
            }
        }
        let end = marks.get(i + 1).map_or(body.len(), |next| next.start);
        let mut item = body[mark.end..end].trim();
        if bullets
            && i + 1 == marks.len()
            && let Ok(Some(m)) = look!(
                r"(?<=[.!?])\s+(?=(?i:so|that['’]s all|that is all)\b)|\s+(?=So (?:this|that)\b)"
            )
            .find(item)
        {
            closing = format!("\n\n{}", &item[m.end()..]);
            item = &item[..m.start()];
        }
        if re!(r"[\w)][,;.]$").is_match(item) {
            item = &item[..item.len() - 1];
        }
        if shopping
            && let Some(purchase) =
                re!(r"(?i)^(?:I would like to|I['’]d like to|I want to) buy\s+").find(item)
        {
            item = &item[purchase.end()..];
        }
        if literal().is_match(item)
            || !item.contains(char::is_alphanumeric)
            || re!(r"[.!?]\s").is_match(item)
        {
            return None;
        }
        if title.is_empty()
            && !points
            && (item.split_whitespace().count() > 6
                || re!(r"(?i)^(?:I|we|you|he|she|it|they|is|was|are|were)\b").is_match(item))
        {
            return None;
        }
        let prefix = if bullets {
            "-".into()
        } else {
            format!("{}.", i + 1)
        };
        rows.push(format!("{prefix} {}", item_case(item)));
    }
    let intro = look!(r"(?i)(?:^|(?<=[.!?])\s+)so[, ]*$").replace(intro, "");
    let opening = if !intro.is_empty() {
        format!("{intro}\n\n")
    } else if !title.is_empty() {
        format!("{title}:\n\n")
    } else {
        String::new()
    };
    Some(format!("{opening}{}{closing}", rows.join("\n")))
}

pub fn offline(text: &str, language: &str, rules: &Rules) -> String {
    let text = if language
        .split(['-', '_'])
        .next()
        .is_some_and(|s| s.eq_ignore_ascii_case("en"))
    {
        re!(r"(?i)\b(?:um+|uh+)\b[,.!?;:]?\s*").replace_all(text, "")
    } else {
        text.into()
    };
    let text = spoken_list(&commands(text.trim(), language), language);
    let text = re!(r"[ \t]{2,}").replace_all(&text, " ");
    let text = re!(r"[ \t]+([,.!?;:])").replace_all(&text, "$1");
    replace(&text, rules, None).0
}

pub(crate) fn fold(text: &str) -> String {
    UniCase::new(text).to_folded_case()
}

pub(crate) fn words(text: &str) -> Vec<String> {
    // The original word class includes Unicode letters, numbers and '_'.
    re!(r"[\p{L}\p{N}_]+")
        .find_iter(&fold(text))
        .map(|w| w.as_str().to_owned())
        .collect()
}
fn list_preserves(raw: &str, result: &str) -> bool {
    let source = fold(raw);
    let raw = source.as_str();
    let mut original = Vec::new();
    let mut starts = Vec::new();
    let mut explicit = HashSet::new();
    let points = cues(raw, true);
    for token in re!(r"(?m)^- |[\p{L}\p{N}_]+").find_iter(raw) {
        if token.as_str() == "- " {
            explicit.insert(original.len());
        } else {
            starts.push(token.start());
            original.push(token.as_str().to_owned());
        }
    }
    let minimum = if explicit.is_empty() { 2 } else { 1 };
    let (mut pos, mut items) = (0, 0);
    let mut bullet_index = None;
    for line in result.lines() {
        let mark = re!(r"^(?:-|([1-9]\d*)\.) ").captures(line);
        let row = words(&line[mark.as_ref().map_or(0, |m| m[0].len())..]);
        if mark.is_none() && !row.is_empty() {
            bullet_index = re!(r"(?i)\bbullet points\b").is_match(line).then_some(0);
        }
        if let Some(mark) = mark {
            if row.is_empty() {
                return false;
            }
            items += 1;
            let number = mark.get(1).map(|v| v.as_str());
            if let Some(n) = &mut bullet_index {
                *n += 1;
            }
            if number.is_some() || !explicit.remove(&pos) {
                let mut allowed = vec![
                    "also".to_string(),
                    "next".into(),
                    "then".into(),
                    "finally".into(),
                ];
                let mut ordinal_skip = 0;
                if let Some(n) = number {
                    allowed.extend([n.to_string(), format!("number {n}")]);
                    if let Ok(i @ 1..=10) = n.parse::<usize>() {
                        allowed.extend([
                            CARDINALS[i - 1].into(),
                            format!("number {}", CARDINALS[i - 1]),
                            ORDINALS[i - 1].into(),
                        ]);
                    }
                } else if let (Some(n), Some(start)) = (bullet_index, starts.get(pos))
                    && let Ok(i) = points.binary_search_by_key(start, |cue| cue.start)
                    && points[i].number == n
                    && !literal().is_match(&raw[points[i].end..])
                {
                    // Match the original punctuation. Rejoining the words would
                    // make "first-class" look like a removable spoken ordinal.
                    ordinal_skip = starts[pos..].partition_point(|&offset| offset < points[i].end);
                }
                for skip in 0..=ordinal_skip.max(3).min(original.len() - pos) {
                    let phrase = original[pos..pos + skip].join(" ");
                    if skip > 0
                        && skip != ordinal_skip
                        && phrase != "and"
                        && !allowed.iter().any(|a| {
                            a == phrase.strip_prefix("and ").unwrap_or(&phrase) || a == &phrase
                        })
                    {
                        continue;
                    }
                    if original[pos + skip..].starts_with(&row) {
                        pos += skip;
                        break;
                    }
                }
            }
        }
        if !original[pos..].starts_with(&row) {
            return false;
        }
        pos += row.len();
    }
    explicit.is_empty() && items >= minimum && pos == original.len()
}

#[derive(Clone, Copy, PartialEq)]
enum Marker {
    Bullet,
    Break(usize),
}

fn layout(text: &str) -> (Vec<String>, HashMap<usize, Vec<Marker>>) {
    let mut tokens = Vec::new();
    let mut layout: HashMap<usize, Vec<Marker>> = HashMap::new();
    for t in re!(r"(?m)^- |[\p{L}\p{N}_]+|\n+")
        .find_iter(&fold(text))
        .map(|m| m.as_str())
    {
        let marker = if t == "- " {
            Marker::Bullet
        } else if t.starts_with('\n') {
            Marker::Break(t.len())
        } else {
            tokens.push(t.to_owned());
            continue;
        };
        layout.entry(tokens.len()).or_default().push(marker);
    }
    (tokens, layout)
}

fn preserves_layout(raw: &str, result: &str) -> bool {
    let (a, mut required) = layout(raw);
    if required.is_empty() {
        return true;
    }
    let (b, mut actual) = layout(result);
    let Some(blocks) = alignment::blocks(&a, &b, true) else {
        return false;
    };
    for block in blocks {
        for i in 0..=block.len {
            let (src, dst) = (block.old + i, block.new + i);
            if let (Some(want), Some(got)) = (required.get(&src), actual.get(&dst))
                && (want == got || want.iter().eq(got.iter().filter(|m| **m != Marker::Bullet)))
            {
                required.remove(&src);
                actual.remove(&dst);
            }
        }
    }
    required.is_empty()
}

pub fn validate(raw: &str, result: &str, explicit_layout: bool) -> bool {
    if result.trim().is_empty()
        || result.contains('\0')
        || (raw != result && (raw.contains('\t') || raw.contains("  ")))
    {
        return false;
    }
    if explicit_layout && !preserves_layout(raw, result) {
        return false;
    }
    if re!(r"(?m)^- ").is_match(raw) || re!(r"(?m)^(?:-|[1-9]\d*\.) ").is_match(result) {
        if raw != result && spoken_list(raw, "") == result {
            return true;
        }
        if !list_preserves(raw, result) {
            return false;
        }
    } else {
        let (a, b) = (words(raw), words(result));
        if a.is_empty() || !(0.65..=1.35).contains(&(b.len() as f64 / a.len() as f64)) {
            return false;
        }
        let Some(blocks) = alignment::blocks(&a, &b, false) else {
            return false;
        };
        let matched: usize = blocks.iter().map(|block| block.len).sum();
        if matched * 20 < (a.len() + b.len()) * 7 {
            return false;
        }
        let mut counts = HashMap::new();
        for w in &a {
            *counts.entry(w).or_insert(0i32) += 1;
        }
        for w in &b {
            *counts.entry(w).or_default() -= 1;
        }
        if a.windows(2).any(|w| w[0] == w[1] && counts[&w[0]] > 0) {
            return false;
        }
    }
    let code = look!(
        r"\x60\x60\x60|\x60[^\x60\n]+\x60|(?<!\w)--[\w-]+|\b\w*_\w+\b|\b[a-z]+[A-Z]\w*\b|==|!=|<=|>=|=>|->|&&|\|\||::|(?<=\w)\s*[=<>]\s*(?=\w)|\b\w+(?:\.\w+)+\b|\b\w+(?:\+\+|#)|\b\w+\([^()\n]*\)"
    );
    if !code
        .find_iter(raw)
        .flatten()
        .map(|m| m.as_str())
        .eq(code.find_iter(result).flatten().map(|m| m.as_str()))
    {
        return false;
    }
    re!(r"https?://[^\s]+|\b\w*\d\w*(?:[./:-]\w+)*")
        .find_iter(raw)
        .all(|m| result.contains(m.as_str().trim_end_matches(['.', ',', '!', '?'])))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replacement_is_single_pass_longest_first_and_exact() {
        let rules = Rules::from([
            ("sea".into(), "blue".into()),
            ("sea lum".into(), "Caelum".into()),
            ("Caelum".into(), "sky".into()),
            ("remove".into(), "".into()),
        ]);
        assert_eq!(
            replace(
                "SEA LUM and Caelum remove. seagull",
                &rules,
                Some("sea lum")
            ),
            ("Caelum and sky. seagull".into(), 1)
        );
    }
    #[test]
    fn explicit_commands_and_lists() {
        assert_eq!(
            commands("Notes. New paragraph. Bullet point. Rice.", "en"),
            "Notes.\n\n- Rice."
        );
        assert_eq!(commands("A new line of work", "en"), "A new line of work");
        assert_eq!(commands("New line.", "fr"), "New line.");
        for (input, expected) in [
            (
                "shopping list first apples second a third of a pound of cheese",
                "Shopping list:\n\n1. Apples\n2. A third of a pound of cheese",
            ),
            (
                "Here is the test result. So first point was to check the spacing in bullet points. Second was to check the heading and third point was to review the dates.",
                "Here is the test result.\n\n1. To check the spacing in bullet points\n2. To check the heading\n3. To review the dates",
            ),
            (
                "Bullet points: first point was tea, second one was coffee.",
                "Bullet points:\n\n- Tea\n- Coffee",
            ),
        ] {
            assert_eq!(offline(input, "en-US", &Rules::new()), expected);
        }
        for input in [
            "The first point is on the second floor of the third building.",
            "Shopping list first flour third eggs.",
            "First aid is on the second floor of the third building.",
            "The first point is that July second is a holiday.",
        ] {
            assert_eq!(spoken_list(input, "en"), input);
        }
    }
    #[test]
    fn similar_words_cannot_hide_dropped_content() {
        assert!(!validate(
            "Pick up the red folder and return the blue folder",
            "Pick up the red and the folder",
            false
        ));
        assert!(!validate(
            "hang Tuesday green home send phone blue red send",
            "hang Tuesday green home phone send",
            false
        ));
        assert!(validate(
            "Die Straße ist frei",
            "Die STRASSE ist frei.",
            false
        ));
        assert!(preserves_layout(
            "section\n\n- alpha\n- beta",
            "Section\n\n- alpha\n- beta."
        ));
        assert!(!preserves_layout("one two\n\nthree", "one two\n- \nthree"));
    }

    #[test]
    fn conservative_validation() {
        assert!(validate("hello world", "Hello, world.", false));
        assert!(validate("नमस्ते world", "नमस्ते, world.", false));
        assert!(validate("Notes.\n\n- rice.", "Notes.\n\n- Rice.", true));
        for (raw, edit) in [
            ("Notes.\n\n- rice.", "Notes. Rice."),
            ("very very good", "Very good."),
            ("use retry_count here", "Use RETRY_COUNT here."),
            ("call 5551234 tomorrow", "Call 5551235 tomorrow."),
            ("Rice.", "- Rice."),
        ] {
            assert!(!validate(raw, edit, true));
        }
    }
}
