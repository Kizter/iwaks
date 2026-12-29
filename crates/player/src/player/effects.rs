//! Putting a [`Shape`] into the running cores without a click.
//!
//! Three ways, from gentle to rough:
//! * a value changes: commands to the running chain, in small steps;
//! * a stage comes or goes: a new chain, behind a short dip in the volume;
//! * nothing is heard: a new chain at once.
//!
//! libmpv builds the chain again from its text on every seek and for every
//! song, and forgets what commands changed. So the text is renewed before a
//! seek and a new song, and until then the values are sent again on every tick.
//!
//! Everything here runs on the pump thread.

use super::*;
use crate::engine::CORES;
use crate::shape::{Command, Filters, Format, LABEL};

/// The volume goes down before a new chain and up again after it.
const DIP_EDGE: Duration = Duration::from_millis(200);
/// libmpv is this far ahead of what is heard, so the new chain takes a while.
const DIP_REST: Duration = Duration::from_millis(350);
/// Ticks a chain may be deaf to commands before it counts as broken. Only those
/// in which the song moves on: after a seek there is none until data arrives.
const DEAF_TICKS: u32 = 5;

/// What one core runs.
#[derive(Debug, Clone, Default)]
struct Slot {
    format: Format,
    /// The filters in the text libmpv has. `None` for no chain.
    built: Option<Filters>,
    /// The filters as they are now, after commands.
    running: Option<Filters>,
    glide: Option<Glide>,
}

#[derive(Debug, Clone)]
struct Glide {
    from: Filters,
    to: Filters,
    step: usize,
    steps: usize,
}

#[derive(Debug)]
struct Dip {
    since: Instant,
    built: bool,
}

impl Dip {
    /// What is left of the sound, 0 to 1.
    fn amplitude(&self) -> f64 {
        let edge = DIP_EDGE.as_secs_f64();
        let at = self.since.elapsed().as_secs_f64();
        let left = if self.built {
            (at - DIP_REST.as_secs_f64()) / edge
        } else {
            1.0 - at / edge
        };
        left.clamp(0.0, 1.0)
    }
}

#[derive(Debug, Default)]
pub(super) struct Effects {
    slots: [Slot; CORES],
    dip: Option<Dip>,
    /// Ticks without an answer from the audible chain.
    deaf: u32,
    /// Where the song was at the last tick.
    position: Option<f64>,
    /// The song plays without the chain, because libmpv could not build it.
    failed: bool,
}

fn send(core: &Mpv, c: &Command) -> bool {
    core.command(&["af-command", LABEL, c.name, &c.value, &c.target])
        .is_ok()
}

impl Player {
    fn target(&self, format: Format) -> Option<Filters> {
        let adjusted = *self.mode.lock().unwrap() == SoundMode::Adjusted;
        adjusted.then(|| self.shape.lock().unwrap().filters(format))
    }

    /// Give a core a chain made for `filters`, whatever it runs now.
    fn build(&self, slot: usize, filters: Option<Filters>) -> bool {
        let Some(core) = self.engine.lock().unwrap().core(slot) else {
            return true;
        };
        let unfolds = {
            let built = &self.effects.lock().unwrap().slots[slot].built;
            built
                .as_ref()
                .zip(filters.as_ref())
                .is_some_and(|(old, new)| old.unfolds_into(new))
        };
        let filters = filters.filter(|f| !f.is_flat());
        let unchanged = {
            let s = &self.effects.lock().unwrap().slots[slot];
            s.built == filters && s.running == filters && s.glide.is_none()
        };
        let text = filters.as_ref().map(Filters::chain).unwrap_or_default();
        if !unchanged {
            if let Err(e) = core.command(&["set", "af", &text]) {
                iwaks_log::line(iwaks_log::Level::Warn, &format!("mpv refused {text} ({e})"));
                return false;
            }
            if unfolds {
                // Gapless playback would keep the output at two channels.
                let _ = core.command(&["ao-reload"]);
            }
        }
        let mut effects = self.effects.lock().unwrap();
        effects.slots[slot].built = filters.clone();
        effects.slots[slot].running = filters;
        effects.slots[slot].glide = None;
        true
    }

    /// Before a song is loaded into `slot`.
    pub(super) fn prepare_effects(&self, slot: usize, format: Format, new_core: bool) {
        self.end_dip();
        {
            let mut effects = self.effects.lock().unwrap();
            if new_core {
                effects.slots[slot] = Slot::default();
            }
            effects.slots[slot].format = format;
            if slot == self.engine.lock().unwrap().active_slot() {
                effects.failed = false;
                effects.deaf = 0;
                effects.position = None;
            }
        }
        self.build(slot, self.target(format));
    }

    /// Before a seek: libmpv builds the chain again from its text.
    pub(super) fn renew_chain(&self) {
        let slot = self.engine.lock().unwrap().active_slot();
        let s = {
            let mut effects = self.effects.lock().unwrap();
            effects.deaf = 0;
            effects.position = None;
            effects.slots[slot].clone()
        };
        if let Some(running) = s.glide.map(|g| g.to).or(s.running) {
            self.build(slot, Some(running));
        }
    }

    /// The shape, the mode or the format changed. False when libmpv refused.
    /// `at_once` when nothing may be heard with the old sound.
    pub(super) fn update_effects(&self, at_once: bool) -> bool {
        let (slots, active) = {
            let engine = self.engine.lock().unwrap();
            (engine.live_slots(), engine.active_slot())
        };
        let fading = self.fade.lock().unwrap().is_some();
        let heard = !at_once
            && !self.stopped.load(Ordering::SeqCst)
            && !self.opening.load(Ordering::SeqCst)
            && self.queue.lock().unwrap().current().is_some()
            && !self.api().get_flag("pause").unwrap_or(true);
        {
            let mut effects = self.effects.lock().unwrap();
            effects.failed = false;
            effects.deaf = 0;
        }
        let mut all = true;
        for slot in slots {
            let s = self.effects.lock().unwrap().slots[slot].clone();
            let target = self.target(s.format);
            let fitted = s
                .running
                .as_ref()
                .zip(target.as_ref())
                .and_then(|(from, to)| Some((from.clone(), from.fitted(to)?)));
            match fitted {
                Some((from, to)) if heard && (slot == active || fading) => {
                    let steps = from.steps(&to);
                    self.effects.lock().unwrap().slots[slot].glide = Some(Glide {
                        from,
                        to,
                        step: 0,
                        steps,
                    });
                }
                // A flat one in place of none is no change.
                _ if s.running.is_none() && target.as_ref().is_none_or(Filters::is_flat) => {}
                _ if heard && slot == active && !fading => {
                    let mut effects = self.effects.lock().unwrap();
                    if effects.dip.as_ref().is_none_or(|dip| dip.built) {
                        // From where the volume is, if it is still coming up.
                        let level = effects.dip.as_ref().map_or(1.0, Dip::amplitude);
                        let now = Instant::now();
                        let done = DIP_EDGE.mul_f64(1.0 - level);
                        effects.dip = Some(Dip {
                            since: now.checked_sub(done).unwrap_or(now),
                            built: false,
                        });
                    }
                }
                _ => all &= self.build(slot, target),
            }
        }
        let waiting = {
            let effects = self.effects.lock().unwrap();
            effects.dip.as_ref().is_some_and(|dip| !dip.built)
        };
        if at_once && waiting {
            self.end_dip();
        }
        all
    }

    /// Silence now, and the volume back once a new output surely plays what
    /// was set up for it.
    pub(super) fn hush(&self) {
        self.effects.lock().unwrap().dip = Some(Dip {
            since: Instant::now(),
            built: true,
        });
        self.apply_volume_to_audible();
    }

    /// One step of whatever is under way. True while there is more to do, so
    /// that the pump comes back soon.
    pub(super) fn advance_effects(&self) -> bool {
        let slots = self.engine.lock().unwrap().live_slots();
        let mut busy = false;
        for slot in slots {
            let Some(mut glide) = self.effects.lock().unwrap().slots[slot].glide.take() else {
                continue;
            };
            glide.step += 1;
            let part = glide.step as f64 / glide.steps as f64;
            self.go_to(slot, glide.from.towards(&glide.to, part));
            if glide.step < glide.steps {
                busy = true;
                self.effects.lock().unwrap().slots[slot].glide = Some(glide);
            }
        }

        let dip = {
            let effects = self.effects.lock().unwrap();
            effects.dip.as_ref().map(|d| (d.since.elapsed(), d.built))
        };
        let Some((elapsed, built)) = dip else {
            return busy;
        };
        if !built && elapsed >= DIP_EDGE {
            self.build_audible();
            // From here, however long building took.
            self.effects.lock().unwrap().dip = Some(Dip {
                since: Instant::now(),
                built: true,
            });
        } else if built && elapsed >= DIP_REST + DIP_EDGE {
            self.effects.lock().unwrap().dip = None;
        }
        if self.fade.lock().unwrap().is_none() {
            self.apply_volume_to_audible();
        }
        true
    }

    fn build_audible(&self) {
        let slot = self.engine.lock().unwrap().active_slot();
        let format = self.effects.lock().unwrap().slots[slot].format;
        self.build(slot, self.target(format));
    }

    /// Finish a dip without waiting, for when the song changes anyway.
    pub(super) fn end_dip(&self) {
        let Some(dip) = self.effects.lock().unwrap().dip.take() else {
            return;
        };
        if !dip.built {
            self.build_audible();
        }
        self.apply_volume_to_audible();
    }

    /// What a dip leaves of the volume, 0 to 1.
    pub(super) fn dip_level(&self) -> f64 {
        let effects = self.effects.lock().unwrap();
        // libmpv's volume is cubic; even steps in amplitude click least.
        effects.dip.as_ref().map_or(1.0, |d| d.amplitude().cbrt())
    }

    fn go_to(&self, slot: usize, next: Filters) {
        let running = self.effects.lock().unwrap().slots[slot].running.clone();
        let core = self.engine.lock().unwrap().core(slot);
        if let (Some(running), Some(core)) = (running, core) {
            for c in running.commands(&next) {
                // One that is lost is sent again by `check_effects`.
                send(&core, &c);
            }
            self.effects.lock().unwrap().slots[slot].running = Some(next);
        }
    }

    /// On every tick: is the format what we thought, and does the chain that is
    /// heard still do what it should?
    pub(super) fn check_effects(&self) {
        if self.stopped.load(Ordering::SeqCst)
            || self.opening.load(Ordering::SeqCst)
            || self.effects.lock().unwrap().dip.is_some()
            || self.queue.lock().unwrap().current().is_none()
        {
            return;
        }
        let slot = self.engine.lock().unwrap().active_slot();
        let api = self.api();
        let read = |name: &str| api.get_i64(&format!("audio-params/{name}")).ok();
        if let Some((rate, channels)) = read("samplerate").zip(read("channel-count")) {
            let format = Format { rate, channels };
            let known =
                std::mem::replace(&mut self.effects.lock().unwrap().slots[slot].format, format);
            // The library knows no channels, so 1 and 2 are the same to it.
            let same = known.rate == rate && (known.channels > 2) == (channels > 2);
            if !same && !self.update_effects(false) {
                return;
            }
        }
        let s = self.effects.lock().unwrap().slots[slot].clone();
        let (Some(built), Some(running)) = (s.built, s.running) else {
            return;
        };
        let mut commands = built.commands(&running);
        if commands.is_empty() {
            commands.push(running.probe());
        }
        let mut deaf = 0;
        if !api.get_flag("pause").unwrap_or(true) {
            let alive = commands.iter().filter(|c| send(&api, c)).count() > 0;
            let now = api.get_double("playback-time").ok();
            let mut effects = self.effects.lock().unwrap();
            let last = std::mem::replace(&mut effects.position, now);
            let moves = last.zip(now).is_some_and(|(last, now)| now > last);
            if alive {
                effects.deaf = 0;
            } else if moves {
                effects.deaf += 1;
            }
            deaf = effects.deaf;
        }
        if deaf >= DEAF_TICKS {
            iwaks_log::line(
                iwaks_log::Level::Warn,
                &format!("the sound settings do not work here: {}", built.chain()),
            );
            // Without the settings it may be a lot louder than the user wants, so
            // going on is up to them.
            self.set_pause_everywhere(true);
            self.build(slot, None);
            self.effects.lock().unwrap().failed = true;
        }
    }

    pub(super) fn effects_failed(&self) -> bool {
        self.effects.lock().unwrap().failed
    }

    /// What the headroom takes from the song that plays, in dB.
    pub(super) fn headroom_db(&self) -> f64 {
        let slot = self.engine.lock().unwrap().active_slot();
        let format = self.effects.lock().unwrap().slots[slot].format;
        self.shape.lock().unwrap().filters(format).headroom
    }
}

#[cfg(test)]
impl Player {
    pub(super) fn text_is_current(&self, slot: usize) -> bool {
        let s = &self.effects.lock().unwrap().slots[slot];
        s.built == s.running && s.glide.is_none()
    }

    pub(super) fn is_dipping(&self) -> bool {
        self.effects.lock().unwrap().dip.is_some()
    }

    pub(super) fn is_gliding(&self) -> bool {
        let effects = self.effects.lock().unwrap();
        effects.slots.iter().any(|s| s.glide.is_some())
    }
}
