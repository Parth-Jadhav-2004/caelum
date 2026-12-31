use super::*;

fn hint(engine: &str, id: &str) -> String {
    if engine == "online" {
        return "Cloud speech sends your vocabulary to the transcription provider as a prompt."
            .into();
    }
    if id.is_empty() {
        return "Choose a local model to see its vocabulary support.".into();
    }
    match models::find(id).map(|m| m.runtime.as_str()) {
        Some("faster-whisper") => {
            format!("{id} uses vocabulary as a Whisper initial prompt on this computer.")
        }
        Some("sherpa-transducer") => format!(
            "{id} uses Parakeet hotwords on this computer. Punctuation is filtered and unsupported characters can cause a phrase to be skipped."
        ),
        Some("tinyasr") => {
            "TinyASR uses your vocabulary as hints on this computer. Punctuation is filtered."
                .into()
        }
        _ => format!("{id} transcribes without vocabulary hints."),
    }
}
fn words(s: &str) -> Vec<String> {
    s.split([',', '\n'])
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
        .collect()
}
impl Workspace {
    pub(super) fn dictionary(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let s = &self.draft.stt;
        let c = &self.draft.cleanup;
        let field = |id, label| self.labeled(id, label).flex_1().min_w(px(144.));
        let mut body = vstack()
            .gap(px(16.))
            .child(text(hint(&s.engine, &s.local_model), 14., p.quiet))
            .when(s.fallback != "none", |d| {
                d.child(note(
                    format!("Fallback · {}", hint(&s.fallback, &s.local_model)),
                    p,
                ))
            })
            .child(
                hstack()
                    .gap(px(12.))
                    .items_end()
                    .child(field("word", "New word"))
                    .child(button(
                        p,
                        cx,
                        "add-word",
                        "Add",
                        if self.value("word", cx).trim().is_empty() {
                            Tone::DisabledPrimary
                        } else {
                            Tone::Primary
                        },
                        Cmd::AddWords,
                    )),
            );
        let mut list = vstack();
        for (i, word) in words(&s.vocabulary).into_iter().enumerate() {
            list = list.child(
                hstack()
                    .min_h(px(48.))
                    .border_b_1()
                    .border_color(p.border)
                    .justify_between()
                    .child(text(word.clone(), 14., p.ink).flex_1())
                    .child(
                        button(
                            p,
                            cx,
                            format!("drop-word-{i}"),
                            "Remove",
                            Tone::Quiet,
                            Cmd::DropWord(i),
                        )
                        .aria_label(format!("Remove {word}")),
                    ),
            );
        }
        let scope = c.online_replacements;
        let label = "Also apply replacements to Cloud dictation";
        let scope_note = if scope {
            "Future Cloud transcripts will use all saved rules."
        } else {
            "Saved rules will be skipped for Cloud transcripts."
        };
        let disabled = self.value("heard", cx).trim().is_empty();
        body = body
            .child(list)
            .child(title("Replacements", p).pt(px(16.)))
            .child(note("Local dictation always uses saved rules. Caelum applies them on this computer after cleanup. Leave the replacement empty to remove a phrase.", p))
            .child(self.setting(label, scope_note, toggle(p, cx, label, scope, Cmd::Toggle("online-rules")), false))
            .child(hstack().items_end().flex_wrap().gap(px(12.))
                .child(field("heard", "Spoken phrase"))
                .child(field("replacement", "Replacement text"))
                .child(button(p, cx, "add-rule", "Add replacement", if disabled { Tone::DisabledPrimary } else { Tone::Primary }, Cmd::AddRule)));
        let mut rules = vstack();
        for (i, (from, to)) in c.replacements.iter().enumerate() {
            rules = rules.child(
                hstack()
                    .min_h(px(48.))
                    .border_b_1()
                    .border_color(p.border)
                    .gap(px(12.))
                    .child(
                        text(
                            format!("{from} → {}", if to.is_empty() { "(remove)" } else { to }),
                            14.,
                            p.ink,
                        )
                        .flex_1(),
                    )
                    .child(
                        button(
                            p,
                            cx,
                            format!("remove-rule-{i}"),
                            "Remove",
                            Tone::Quiet,
                            Cmd::DropRule(from.clone()),
                        )
                        .aria_label(format!("Remove replacement {from}")),
                    ),
            );
        }
        body.child(rules)
    }
    pub(super) fn rule_action(
        &mut self,
        cmd: Cmd,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.can_edit()?;
        let mut cfg = self.draft.clone();
        let mut items = words(&cfg.stt.vocabulary);
        match cmd {
            Cmd::AddWords => {
                for word in words(&self.value("word", cx)) {
                    if !items.contains(&word) {
                        items.push(word);
                    }
                }
                cfg.stt.vocabulary = items.join(", ");
            }
            Cmd::DropWord(i) => {
                ensure!(
                    i < items.len(),
                    "This vocabulary entry has already been removed."
                );
                items.remove(i);
                cfg.stt.vocabulary = items.join(", ");
            }
            Cmd::DropRule(ref key) => {
                cfg.cleanup.replacements.shift_remove(key);
            }
            Cmd::AddRule => {
                let from = self.value("heard", cx).trim().to_owned();
                ensure!(!from.is_empty(), "Enter a spoken phrase.");
                cfg.cleanup
                    .replacements
                    .insert(from, self.value("replacement", cx).trim().to_owned());
            }
            _ => return Ok(()),
        }
        cfg.validate()?;
        self.draft = cfg;
        self.dirty = true;
        if matches!(cmd, Cmd::AddWords) {
            self.put("word", "", w, cx);
        }
        if matches!(cmd, Cmd::AddRule) {
            self.put("heard", "", w, cx);
            self.put("replacement", "", w, cx);
        }
        self.schedule_save(w, cx);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::words;
    #[test]
    fn tinyasr_describes_local_hints() {
        assert!(super::hint("local", "tinyasr-hi-mr-ur").contains("vocabulary as hints"));
    }

    #[test]
    fn vocabulary_preserves_phrases_and_skips_blank_entries() {
        assert_eq!(
            words(" Caelum,\nRust,New York,  "),
            ["Caelum", "Rust", "New York"]
        );
    }
}
