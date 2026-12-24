//! Speech queues, remarks, `stateChangeNotify`, and `talk_step`.

use super::*;

/// A tuple from five script words (`talking.md` rule 14: the file as a
/// 16-bit number, the others as single bytes); `None` if one is not a
/// number.
pub(crate) fn tuple_of(words: &[String]) -> Option<Tuple> {
    if words.len() != 5 || !words.iter().all(|w| looks_like_number(w)) {
        return None;
    }
    let n = |k: usize| number_value(&words[k]) as i64;
    Some(Tuple::new(n(0) as u16, n(1) as u8, n(2) as u8, n(3) as u8, n(4) as u8))
}

impl WorldState {
    /// The `KQMonster` (or Connor) called `name`, as the world writes it
    /// (`talking.md` rule 6).
    pub(crate) fn monster_name(&self, name: &str) -> Option<String> {
        if name.eq_ignore_ascii_case(CONNOR) {
            return Some(CONNOR.to_string());
        }
        self.monsters.iter().find(|m| m.name.eq_ignore_ascii_case(name)).map(|m| m.name.clone())
    }

    /// Where the object called `name` stands now (its placement's
    /// position; Connor's from the caller), `None` if there is none.
    pub fn object_point(&self, name: &str) -> Option<[f32; 3]> {
        if name.eq_ignore_ascii_case(CONNOR) {
            return self.connor_at;
        }
        if self.is_gone(name) {
            return None;
        }
        if let Some(i) = self.door_index(name) {
            return Some(self.doors[i].door.placement().position);
        }
        if let Some(i) = self.chest_index(name) {
            return Some(self.chests[i].chest.placement().position);
        }
        if let Some(i) = self.object_index(name) {
            return Some(self.objects[i].player.placement().position);
        }
        if let Some(i) = self.anim_index(name) {
            return Some(self.anims[i].player.placement().position);
        }
        if let Some(i) = self.river_control_index(name) {
            return Some(self.river_controls[i].placement.position);
        }
        if let Some(m) = self.monsters.iter().find(|m| m.name.eq_ignore_ascii_case(name)) {
            return Some(m.position);
        }
        if let Some(o) = self.items.get(name) {
            return o.placement().map(|p| p.position);
        }
        self.live_clickable(name).map(|i| self.clickables[i].placement.position)
    }

    /// `KQMonster::speak <issuer> <to> <file> <noun> <verb> <case> <first>
    /// <last> [nofade]` (`talking.md` rules 6-9).
    pub(crate) fn speak(&mut self, words: &[String], at: &str) -> String {
        let usage = "usage: KQMonster::speak <issuer> <to> <file> <noun> <verb> <case> <first> <last> [nofade]";
        if !(9..=10).contains(&words.len()) {
            self.note(format!("{at}: {usage} (got {} words); nothing", words.len()));
            return "1".into();
        }
        let Some(first) = tuple_of(&words[3..8]) else {
            self.note(format!("{at}: {usage}: a number is not a number: '{}'; nothing", words.join(" ")));
            return "1".into();
        };
        if !looks_like_number(&words[8]) {
            self.note(format!("{at}: {usage}: <last> '{}' is not a number; nothing", words[8]));
            return "1".into();
        }
        // Rule 6: `nofade` only as the 10th word, exactly.
        let nofade = words.get(9).is_some_and(|w| w == "nofade");
        if words.len() == 10 && !nofade {
            self.note(format!("{at}: 10th word '{}' is not 'nofade': ignored", words[9]));
        }
        let Some(issuer) = self.monster_name(&words[1]) else {
            self.note(format!("{at}: console: '{}' is not KQMonster; nothing (rule 6)", words[1]));
            return "1".into();
        };
        // Rule 8: Connor or the partner while either is in its talk state.
        if self.speak_ignored(&issuer) {
            self.talk_note(format!("{at}: KQMonster::speak {issuer}: ignored: {issuer} or the conversation's partner is in a talk state (talking.md rule 8)"));
            return "0".into();
        }
        let last_word = number_value(&words[8]) as i64 as u8;
        let last = if last_word == 0 {
            match self.talk.book.last_of_run(first) {
                Some(l) => l,
                None => {
                    self.note(format!("{at}: <last> 0 and line {first} is not in its message file: tried as one line (it will be dropped)"));
                    first.seq
                }
            }
        } else {
            last_word
        };
        let s = Speak { issuer: issuer.clone(), first, last, nofade };
        let to = &words[2];
        let head = format!("{at}: KQMonster::speak {issuer} to {to}: {first}…{last}{}", if last_word == 0 { " (<last> 0)" } else { "" });
        let now = self.now();
        let line = if to.eq_ignore_ascii_case(&issuer) {
            format!("{head}: to itself, no turn; {}", self.talk.queue(&s, now))
        } else {
            match self.object_point(to) {
                None => format!("{head}: no object '{to}': no turn; {}", self.talk.queue(&s, now)),
                Some(_) if issuer == CONNOR && !self.connor_can_turn => {
                    format!("{head}: Connor is not in Wait or Move: no turn; {}", self.talk.queue(&s, now))
                }
                Some(p) if issuer == CONNOR => {
                    use crate::connor_auto::{AutoKind, AutoMove};
                    self.requests.push(Request::ConnorAuto { auto: AutoMove::new(AutoKind::Point, [p[0], p[1]], None), at: at.to_string() });
                    format!("{head}: Connor turns to face {to} at ({:.0}, {:.0}) (rule 7); {}", p[0], p[1], self.talk.queue_later(s, now))
                }
                Some(p) => {
                    // characters.md rule 23 (M4 4d-4): the character turns,
                    // unless noTurn.
                    let turned = match self.character_index(&issuer) {
                        Some(i) => self.anims[i].character.as_mut().unwrap().ask_turn([p[0], p[1]]).to_string(),
                        None => "not a drawn character: nothing turns".to_string(),
                    };
                    self.character_log.push(format!("update {}: {issuer}: speak to {to}: {turned}", self.updates));
                    format!(
                        "{head}: {issuer} turns to face {to} at ({:.0}, {:.0}) (rule 7, Q103 d: always, no state check): {turned}; {}",
                        p[0],
                        p[1],
                        self.talk.queue_later(s, now)
                    )
                }
            }
        };
        self.talk_note(line);
        "0".into()
    }

    /// A line for the current log and `talk.log`.
    fn talk_note(&mut self, line: String) {
        self.talk.log.push(format!("t {:8.3}: {line}", self.now()));
        self.note(line);
    }

    /// `KQMonster::clearSpeak <name>` (rule 15).
    pub(super) fn clear_speak(&mut self, words: &[String], at: &str) -> String {
        let Some(name) = words.get(1) else {
            self.note(format!("{at}: usage: KQMonster::clearSpeak <name>; nothing"));
            return "1".into();
        };
        let now = self.now();
        self.talk.clear(name, now);
        self.note(format!("{at}: KQMonster::clearSpeak {name} (talk.log)"));
        // conversation.md rule 23: a partner's conversation queue too; the
        // partner to Wait, Connor sent an empty "line finished" (his mouth
        // to rest, his notify group TalkComplete 0 0 0 0 0); his talk state
        // goes on.
        if let Some(line) = self.talk.clear_conv(name, now) {
            let mut notes = vec![line];
            if let Some(i) = self.character_index(name) {
                let a = &mut self.anims[i];
                let who = a.player.name.clone();
                let line = a.character.as_mut().unwrap().set_state(&mut a.player, "Wait", &[], now);
                self.character_note(&who, format!("clearSpeak on a partner: {line} (conversation.md rule 23)"));
                notes.push(format!("{who} to Wait"));
            }
            self.talk.events.push(crate::talk::TalkEvent::Mouth { id: 0, speaker: CONNOR.into(), shape: 0 });
            let data: Vec<String> = vec!["0".into(); 5];
            let recipients = self.notify.get(&CONNOR.to_ascii_lowercase()).cloned().unwrap_or_default();
            for r in &recipients {
                self.queue.send(now, 0.0, r, "TalkComplete", &data, &format!("clearSpeak {name}"));
            }
            notes.push(format!(
                "Connor: an empty line finished: mouth at rest; his notify group gets TalkComplete 0 0 0 0 0: {}",
                if recipients.is_empty() { "nobody".to_string() } else { recipients.join(", ") }
            ));
            self.conversation_note(format!("{at}: KQMonster::clearSpeak {name} on a partner (rule 23): {}; Connor's talk state goes on", notes.join("; ")));
        }
        "0".into()
    }

    /// `KQMonster::testMessage f n v c [s] f n v c [s]` (rule 14): 0 when
    /// the two tuples are equal, 1 otherwise.
    pub(super) fn test_message(&mut self, words: &[String], at: &str) -> String {
        let n = match words.len() {
            9 => 4,
            11 => 5,
            k => {
                self.note(format!(
                    "{at}: usage: KQMonster::testMessage f n v c f n v c; usage: KQMonster::testMessage f n v c s f n v c s (got {k} words); 1"
                ));
                return "1".into();
            }
        };
        let pad = |w: &[String]| -> Vec<String> { w.iter().cloned().chain((n == 4).then(|| "0".to_string())).collect() };
        let (a, b) = (tuple_of(&pad(&words[1..1 + n])), tuple_of(&pad(&words[1 + n..])));
        let equal = a.is_some() && a == b;
        let show = |t: Option<Tuple>| {
            t.map_or("(not numbers)".to_string(), |t| if n == 4 { format!("{} {} {} {}", t.file, t.noun, t.verb, t.case) } else { t.to_string() })
        };
        self.talk_note(format!("{at}: testMessage {} vs {}: {}", show(a), show(b), if equal { "equal: 0" } else { "different: 1" }));
        if equal { "0" } else { "1" }.into()
    }

    /// U-2 (`fighting.md` 7a, Q195 a): a camera flight has ended (the
    /// viewer runs the flights): Cue 201 to Connor, who passes it on.
    pub fn camera_flight_ended(&mut self) {
        let now = self.now();
        self.queue.send(now, 0.0, CONNOR, "KQCueEvent", &["201".to_string(), "0".to_string()], "the end of a camera flight");
        self.note("a camera flight ended: Cue 201 to Connor (fighting.md 7a)");
    }

    /// `KQMonster::stateChangeNotify <recipient> <issuer>` and
    /// `clearStateChangeNotify` (rule 13).
    pub(super) fn state_change_notify(&mut self, words: &[String], at: &str) -> String {
        let [_, recipient, issuer] = words else {
            self.note(format!("{at}: usage: {} <recipient> <issuer>; nothing", words[0]));
            return "1".into();
        };
        let list = self.notify.entry(issuer.to_ascii_lowercase()).or_default();
        let line = if words[0] == "KQMonster::stateChangeNotify" {
            if list.iter().any(|r| r.eq_ignore_ascii_case(recipient)) {
                format!("{recipient} already hears {issuer}")
            } else {
                list.push(recipient.clone());
                format!("{recipient} now hears {issuer}'s TalkComplete and StateChange")
            }
        } else {
            let before = list.len();
            list.retain(|r| !r.eq_ignore_ascii_case(recipient));
            if list.len() < before {
                format!("{recipient} no longer hears {issuer}")
            } else {
                format!("{recipient} did not hear {issuer}; nothing")
            }
        };
        self.talk_note(format!("{at}: {}: {line}", words[0]));
        "0".into()
    }

    /// `characters.md` rules 15-16 (Q156): every character whose state
    /// number changed since the last look sends `StateChange <who> <old>
    /// <new>` to each recipient registered for it, through the queue with
    /// no delay. Connor's number comes from the caller. **Stand-in:** we
    /// look once per update, so two changes in one update are one message
    /// (old = before both). Rule 16a (Q163): "no state" is 0, every
    /// character starts in it, and leaving it is sent with `$4` = 0, also
    /// when the first look already finds a real state (killed or started
    /// before it); a change to it is not sent (we never make one).
    pub fn state_changes(&mut self) {
        let mut now: Vec<(String, Option<u32>, bool)> = Vec::new();
        if let Some(n) = self.connor_state {
            now.push((CONNOR.to_string(), Some(n), false));
        }
        for a in &self.anims {
            if let Some(c) = a.character.as_deref().filter(|_| !a.gone) {
                now.push((a.player.name.clone(), c.state.number(), true));
            }
        }
        let t = self.now();
        for (who, number, character) in now {
            let key = who.to_ascii_lowercase();
            let Some(new) = number else {
                self.state_seen.insert(key, 0);
                continue;
            };
            let seen = self.state_seen.insert(key.clone(), new);
            let Some(old) = seen.or(character.then_some(0)).filter(|&o| o != new) else { continue };
            let recipients = self.notify.get(&key).cloned().unwrap_or_default();
            if recipients.is_empty() {
                continue;
            }
            let data = [who.clone(), old.to_string(), new.to_string()];
            for r in &recipients {
                self.queue.send(t, 0.0, r, "StateChange", &data, &format!("{who}'s state change"));
            }
            self.note(format!("{who}: state {old} -> {new}: StateChange to {} (characters.md rule 15)", recipients.join(", ")));
        }
    }

    /// Connor's built-in remarks (`talking.md` rule 19): one line through
    /// his queue, without turning. Returns a line for the log.
    pub fn connor_remark(&mut self, t: Tuple, what: &str) -> String {
        let s = Speak { issuer: CONNOR.to_string(), first: t, last: t.seq, nofade: false };
        let line = self.talk.queue(&s, self.now());
        format!("Connor's \"{what}\" remark {t}: {line}")
    }

    /// A chest's `Take…` / `Empty…` remark (`talking.md` rule 19,
    /// `chests.md` rules 8-10): its six numbers are the tuple and the last
    /// sequence (`End`, 0: the run). Connor turns to the chest first
    /// unless it has `doNotPointAt`, then the 0.5 s wait; the turn and the
    /// wait go together and don't depend on his state (Q103 e: any state,
    /// unlike `speak`); with `doNotPointAt` queued at once.
    pub(super) fn chest_remark(&mut self, c: &ActiveChest, r: crate::chest::Remark) -> String {
        let [f, n, v, k, q, end] = r.0;
        let first = Tuple::new(f as u16, n as u8, v as u8, k as u8, q as u8);
        let last = if end == 0 { self.talk.book.last_of_run(first).unwrap_or(first.seq) } else { end as u8 };
        let s = Speak { issuer: CONNOR.to_string(), first, last, nofade: false };
        let now = self.now();
        let at = c.chest.placement().position;
        let line = if c.do_not_point_at {
            format!("doNotPointAt: no turn; {}", self.talk.queue(&s, now))
        } else {
            use crate::connor_auto::{AutoKind, AutoMove};
            let why = format!("chest {} remark", c.chest.name);
            self.requests.push(Request::ConnorAuto { auto: AutoMove::new(AutoKind::Point, [at[0], at[1]], None), at: why });
            let state = if self.connor_can_turn { "Wait or Move" } else { "not Wait or Move" };
            format!("Connor ({state}) turns to face the chest at ({:.0}, {:.0}) (any state, Q103 e); {}", at[0], at[1], self.talk.queue_later(s, now))
        };
        format!("{first}…{last}: {line}")
    }

    /// Lines for `talk.log` since the last call.
    pub fn take_talk_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.talk.log)
    }
}

impl Active {
    /// Rule 10 (`Options.cs`): case-insensitive `"true"` / `"1"` enable captions.
    pub(crate) fn captions_enabled(&self) -> bool {
        self.scripts
            .vars
            .get("Options::Captions")
            .is_some_and(|v| v.eq_ignore_ascii_case("true") || v == "1")
    }

    /// Remarks and speech, once per update after the events (M4 4a-2,
    /// `talking.md` rules 7, 10-11): waits after a turn, lines ending and
    /// starting, mouth changes; then each finished line's `TalkComplete`.
    pub(super) fn talk_step(&mut self, now: f64) {
        // Rule 10: captions follow the console variable (Options.cs).
        let captions = self.captions_enabled();
        let mut talk = std::mem::take(&mut self.world.talk);
        let w = &self.world;
        let exists = |name: &str| w.known.contains(&name.to_ascii_lowercase()) && !w.is_gone(name);
        let fresh = talk.events.len();
        let finished = talk.update(now, captions, &exists);
        // Characters (M4 4d-5, characters.md rules 25-28): each mouth code
        // and line end.
        for e in &talk.events {
            match e {
                // conversation.md rule 18: Connor's gesture codes, for his
                // walker (the caller's).
                crate::talk::TalkEvent::Mouth { speaker, shape: shape @ 8..=16, .. } if speaker.eq_ignore_ascii_case(CONNOR) => {
                    self.world.connor_gestures.push(*shape);
                }
                crate::talk::TalkEvent::Mouth { speaker, shape, .. } => {
                    if let Some(i) = self.world.character_index(speaker) {
                        self.world.start_up_character(i, &format!("lip-sync code {shape}"));
                        let a = &mut self.world.anims[i];
                        let line = a.character.as_mut().unwrap().mouth_code(&mut a.player, *shape);
                        self.world.character_note(speaker, line);
                    }
                }
                crate::talk::TalkEvent::End { speaker, .. } => {
                    if let Some(i) = self.world.character_index(speaker) {
                        let c = self.world.anims[i].character.as_mut().unwrap();
                        if c.mouth_moves {
                            // talking.md rule 18a (Q179): the shape back
                            // to 0 is the texture mouth, which he hasn't.
                            self.world.character_note(speaker, "line ended: nothing, the last pose stays (talking.md rule 18a)");
                        } else if !c.geometry && c.mouth != 0 {
                            c.mouth = 0;
                            self.world.character_note(speaker, "line ended: mouth shape 0 (rule 25)");
                        }
                    }
                }
                _ => {}
            }
        }
        let goodbyes = std::mem::take(&mut talk.goodbyes_ended);
        // conversation.md rule 14: a conversation line with a camera number.
        let cuts: Vec<(String, u32, u64)> = talk.events[fresh..]
            .iter()
            .filter_map(|e| match e {
                crate::talk::TalkEvent::Start { issuer, camera: Some(n), conv: true, id, .. } => Some((issuer.clone(), *n, *id)),
                _ => None,
            })
            .collect();
        self.world.talk = talk;
        for (partner, n, id) in cuts {
            self.conversation_camera(&partner, n, id);
        }
        for f in finished {
            // conversation.md rule 15: the conversation's last line ends
            // Connor's talk state, TalkExit before its TalkComplete.
            let ends = f.conv && f.conv_end && self.world.conversation.as_ref().is_some_and(|c| c.entered() && c.partner.eq_ignore_ascii_case(&f.issuer));
            if ends {
                self.conversation_leave("the conversation's last line ended", true);
            }
            // talking.md rule 13a (Q117): the line marked last of a speak in
            // a character's queue: Stop and Wait, before its TalkComplete.
            if f.last {
                if let Some(i) = self.world.character_index(&f.issuer) {
                    self.world.start_up_character(i, "the end of its speak");
                    let a = &mut self.world.anims[i];
                    let line = a.character.as_mut().unwrap().after_speech(&mut a.player);
                    let name = a.player.name.clone();
                    self.world.character_note(&name, format!("line #{}: {line}", f.id));
                }
            }
            self.talk_complete(&f, now);
        }
        // Rule 22: a goodbye ended: TalkExit (no TalkComplete).
        for partner in goodbyes {
            self.talk_exit(&partner);
        }
    }

    /// Rule 13: after every line, `TalkComplete <file> <noun> <verb>
    /// <case> <sequence>` to the issuer's own script at once (never
    /// Connor's: he has none), and through the event queue to every
    /// object registered with `stateChangeNotify` for the issuer. A
    /// registration of the issuer for itself is skipped: that is the
    /// message coming back from the group ("Do not reproduce": the
    /// original decided this by a reused address and sometimes swallowed
    /// the next line's message; ours never does).
    fn talk_complete(&mut self, f: &Finished, now: f64) {
        let t = f.tuple;
        let data: Vec<String> = [t.file as u32, t.noun as u32, t.verb as u32, t.case as u32, t.seq as u32].iter().map(u32::to_string).collect();
        let mut args = vec!["TalkComplete"];
        args.extend(data.iter().map(String::as_str));
        let issuer = f.issuer.clone();
        let own = if issuer == CONNOR {
            "Connor has no script (rule 13)".to_string()
        } else if self.call_named(&issuer, &args) {
            "its own script ran".to_string()
        } else {
            "no script of its own".to_string()
        };
        let recipients = self.world.notify.get(&issuer.to_ascii_lowercase()).cloned().unwrap_or_default();
        let mut sent = Vec::new();
        for r in recipients {
            if r.eq_ignore_ascii_case(&issuer) {
                sent.push(format!("{r}: skipped (the issuer itself: the message coming back from its group)"));
                continue;
            }
            self.world.queue.send(now, 0.0, &r, "TalkComplete", &data, &format!("line #{} of {issuer}", f.id));
            sent.push(format!("{r}: queued"));
        }
        let line = format!(
            "{issuer}: TalkComplete {} (line #{}): {own}; notify group: {}",
            data.join(" "),
            f.id,
            if sent.is_empty() { "nobody".to_string() } else { sent.join(", ") }
        );
        self.world.talk.log.push(format!("t {now:8.3}: {line}"));
        self.world.note(line);
        self.river_dip_after_part1(f, now);
    }

}
