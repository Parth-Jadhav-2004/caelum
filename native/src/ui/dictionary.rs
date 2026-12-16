use super::*;

fn hint(engine: &str, id: &str) -> String {
    if engine == "online" {
        return "Online speech sends your vocabulary to the transcription provider as a prompt."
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
                    .child(self.input("word", "New word").flex_1())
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
        body=body.child(list).child(title("Replacements",p).pt(px(16.)))
            .child(note("Corrections run on this computer after transcription and cleanup. Leave the replacement empty to remove a phrase.",p))
            .child(self.setting("Use replacements for online dictation",if scope{"All saved replacements apply to online and local results."}
                else{"Your replacements currently apply only to local results. Turning this on also applies every saved rule to future online results."},
                toggle(p,cx,"Use replacements for online dictation",scope,Cmd::Toggle("online-rules")),false))
            .child(hstack().flex_wrap().gap(px(12.)).child(self.input("heard","Spoken phrase").flex_1().min_w(px(128.)))
                .child(self.input("replacement","Replacement text").flex_1().min_w(px(128.)))
                .child(button(p,cx,"add-rule","Add replacement",if self.value("heard",cx).trim().is_empty(){Tone::DisabledPrimary}else{Tone::Primary},Cmd::AddRule)));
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
    fn vocabulary_preserves_phrases_and_skips_blank_entries() {
        assert_eq!(
            words(" Caelum,\nRust,New York,  "),
            ["Caelum", "Rust", "New York"]
        );
    }
}
