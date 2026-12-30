//! Keeps the audio path, the recordings and the saved files up to date.

use std::time::Duration;

use eq_audio::Mode;
use eq_audio::apo::Setup;
use eq_core::tr;

use super::*;

/// With the time until which Windows may take to report it.
fn chosen_now(ctx: &Context, id: String) -> Chosen {
    /// More than it needs. After that the choice has failed.
    const PATIENCE: f64 = 3.0;
    (id, ctx.input(|i| i.time) + PATIENCE)
}

impl App {
    /// The device that the user listens to.
    pub(super) fn output(&self) -> Option<&Device> {
        let session = &self.model.session;
        self.devices.iter().find(|d| match session.method {
            OutputMethod::Apo => d.is_default,
            OutputMethod::Relay => session.relay_output.as_ref() == Some(&d.id),
        })
    }

    /// Brings back the sound of the output that the user listens to now.
    pub(super) fn follow_output(&mut self, ctx: &Context) {
        let Some(device) = self.output().cloned() else {
            return;
        };
        let has_changed = self.model.follow_output(&device, &self.devices);
        // Otherwise there is nothing to hear.
        let uses_apo = self.model.session.method == OutputMethod::Apo;
        let is_heard = self.model.session.enabled && (device.has_apo || !uses_apo);
        if has_changed && is_heard {
            let text = if self.model.session.outputs.is_own(&device) {
                tr!(
                    "{}에 따로 설정한 소리로 바꿨습니다",
                    "Switched to the sound of {}",
                    device.name
                )
            } else {
                tr!(
                    "{}에 공통 소리를 적용했습니다",
                    "{} uses the shared sound",
                    device.name
                )
            };
            self.notify(ctx, text, None);
        }
    }

    /// Makes Windows play on another output.
    pub(super) fn choose_output(&mut self, ctx: &Context, id: String) {
        let result = self.backend.set_default_device(&id);
        if self.report(
            ctx,
            tr(
                "출력 장치를 바꾸지 못했습니다",
                "Couldn't change the output device",
            ),
            result,
        ) {
            self.chosen_output = Some(chosen_now(ctx, id));
        }
    }

    /// Makes Windows listen to another microphone.
    pub(super) fn choose_input(&mut self, ctx: &Context, id: String) {
        let result = self.backend.set_default_device(&id);
        if self.report(
            ctx,
            tr(
                "입력 장치를 바꾸지 못했습니다",
                "Couldn't change the input device",
            ),
            result,
        ) {
            self.chosen_input = Some(chosen_now(ctx, id));
            // Otherwise the filter would stay with the one that is no longer used.
            self.model.session.microphone.device = None;
        }
    }

    /// Decides whether the output in use has a sound of its own.
    pub(super) fn set_own_sound(&mut self, ctx: &Context, on: bool) {
        let Some(device) = self.output().cloned() else {
            return;
        };
        self.model.set_own_sound(&device, &self.devices, on);
        let text = if on {
            tr!(
                "이제부터 바꾸는 소리는 {}에만 적용됩니다",
                "Changes now apply to {} only",
                device.name
            )
        } else {
            tr!(
                "{}에도 공통 소리를 적용합니다",
                "{} uses the shared sound again",
                device.name
            )
        };
        self.notify(ctx, text, None);
    }

    /// Brings the audio path in line with the session.
    pub(super) fn sync_audio(&mut self, ctx: &Context) {
        // Before the first scan the microphone would seem to be missing.
        if self.devices.is_empty() && self.mic.devices.is_empty() {
            return;
        }
        let session = &self.model.session;
        let voice = session
            .microphone
            .enabled
            .then_some(&session.microphone.voice);
        if self.voice.as_ref() != voice {
            self.backend.set_voice(voice);
            self.voice = voice.cloned();
        }

        let wanted = self.wanted();
        let now = ctx.input(|i| i.time);
        let retry = self.apo_error.as_ref().is_some_and(|(_, at)| now >= *at);
        if self.applied.as_ref() == Some(&wanted) && !retry {
            self.watch_apo(&wanted, now);
            return;
        }
        let wait = self.applied_at + APPLY_INTERVAL - now;
        if wait > 0.0 {
            ctx.request_repaint_after(Duration::from_secs_f64(wait));
            return;
        }
        self.applied_at = now;
        let result = self.apply(wanted);
        self.apo_error = result.err().map(|e| (e.to_string(), now + RETRY_AFTER));
    }

    /// Other programs may remove what makes Equalizer APO read our setup.
    fn watch_apo(&mut self, applied: &Applied, now: f64) {
        if now < self.verify_at || !self.backend.apo_installed() {
            return;
        }
        self.verify_at = now + VERIFY_INTERVAL;
        if applied.uses_apo()
            && self.apo_error.is_none()
            && let Err(e) = self.backend.verify_apo()
        {
            self.apo_error = Some((e.to_string(), now + RETRY_AFTER));
        }
    }

    /// What the session asks for.
    pub(super) fn wanted(&self) -> Applied {
        let session = &self.model.session;
        let microphone = self.microphone().filter(|_| session.microphone.enabled);
        // Dynamic bands judge the sound before everything else, so a recording must
        // not get anything of the equalizer.
        let profile = if self.is_measuring() {
            Profile {
                bands: Vec::new(),
                ..Profile::flat()
            }
        } else if self.comparing {
            without_bands(&session.profile)
        } else {
            session.profile.clone()
        };
        Applied {
            method: session.method,
            output: session.relay_output.clone(),
            enabled: session.enabled,
            sounds: if self.is_measuring() {
                // The game may play on any of them.
                Sounds {
                    shared: profile.clone(),
                    own: Vec::new(),
                }
            } else {
                session.outputs.sounds(&profile)
            },
            profile,
            microphone: microphone.map(|d| d.guid().to_owned()),
            check: match &self.check {
                Check::Running(Some(probe), _) => Some(probe.output.clone()),
                _ => None,
            },
            visible: self.visible,
        }
    }

    pub(super) fn apply(&mut self, wanted: Applied) -> io::Result<()> {
        self.backend.set_profile(&wanted.profile, wanted.enabled);
        self.backend.set_mode(match wanted.method {
            OutputMethod::Relay => Mode::Relay {
                output: wanted.output.clone(),
            },
            OutputMethod::Apo if wanted.visible => Mode::Monitor,
            OutputMethod::Apo => Mode::Idle,
        });
        let mut result = Ok(());
        if self.backend.apo_installed() {
            let in_apo = wanted.enabled && wanted.method == OutputMethod::Apo;
            result = self.backend.apply_apo(Setup {
                profile: in_apo.then_some(&wanted.sounds.shared),
                own: &wanted.sounds.own,
                microphone: wanted.microphone.as_deref(),
                check: wanted.check.as_deref(),
                plugin: None,
            });
        }
        self.applied = Some(wanted);
        result
    }

    pub(super) fn poll_audio(&mut self, ctx: &Context, hidden: bool) {
        self.devices = self.backend.devices();
        self.status = self.backend.status();
        let dt = ctx.input(|i| i.stable_dt).min(0.25);
        self.meter
            .update(self.status.peak, self.status.limiter_gain, dt);
        self.mic.devices = self.backend.microphones();
        let now = ctx.input(|i| i.time);
        for (chosen, devices) in [
            (&mut self.chosen_output, &self.devices),
            (&mut self.chosen_input, &self.mic.devices),
        ] {
            chosen.take_if(|(id, until)| {
                now > *until || devices.iter().any(|d| d.is_default && d.id == *id)
            });
        }
        (self.mic.status, self.mic.voice) = self.backend.mic_status();
        self.watch_setup(ctx);
        self.mic.input.update(self.mic.status.input_peak, 1.0, dt);
        self.mic.output.update(self.mic.status.output_peak, 1.0, dt);
        self.mic.unreached.take_if(|_| self.mic.status.streams > 0);
        let sample_rate = self.backend.take_samples(&mut self.samples) as f32;
        if sample_rate > 0.0 {
            let analyzer = self
                .analyzer
                .take_if(|a| a.sample_rate() == sample_rate)
                .unwrap_or_else(|| Analyzer::new(sample_rate, SPECTRUM_POINTS));
            let analyzer = self.analyzer.insert(analyzer);
            analyzer.push(&self.samples);
            analyzer.update(dt);
            let follower = self.follower.take();
            if let Some(applied) = self.applied.as_ref().filter(|a| a.enabled) {
                let follower = follower.filter(|f| f.sample_rate() == sample_rate);
                self.follower
                    .insert(follower.unwrap_or_else(|| Follower::new(sample_rate)))
                    .update(&applied.profile, &self.samples);
            }
        }

        // The icon in the notification area keeps the app going then.
        if hidden {
            return;
        }
        // Animate only while someone is looking, games need the GPU.
        let focused = ctx.input(|i| i.focused);
        let silent = self.analyzer.as_ref().is_none_or(Analyzer::is_silent);
        let silent = match self.page {
            Page::Sound => silent,
            Page::Microphone => self.mic.status.streams == 0 && !self.mic.test.is_active(),
            Page::Volume => self.mixing.is_silent(),
            Page::Games | Page::Settings => true,
        };
        // A minimised window is still asked to paint.
        let silent = silent || !self.visible;
        let interval = match (focused, silent) {
            // As often as there are new levels.
            (true, false) if self.page == Page::Volume => Duration::from_millis(33),
            (true, false) => Duration::from_millis(16),
            (true, true) => Duration::from_millis(100),
            (false, false) => Duration::from_millis(66),
            (false, true) => Duration::from_millis(250),
        };
        // egui wakes up earlier by a frame, which would leave no pause at all here.
        let early = Duration::from_secs_f32(ctx.input(|i| i.predicted_dt));
        ctx.request_repaint_after(interval + early);
    }

    /// Tells the user when Equalizer APO has been installed on a device.
    pub(super) fn watch_setup(&mut self, ctx: &Context) {
        let mut installed = None;
        for device in self.devices.iter().chain(&self.mic.devices) {
            let known = self.seen_without_apo.contains(&device.id);
            if !device.has_apo && !known {
                self.seen_without_apo.push(device.id.clone());
            } else if device.has_apo && known && !self.newly_set_up.contains(&device.id) {
                self.newly_set_up.push(device.id.clone());
                installed = Some(device.name.clone());
            }
        }
        if let Some(name) = installed {
            let text = tr!(
                "{name}에 설정했습니다. 소리에 변화가 없으면 PC를 재부팅하세요.",
                "Set up on {name}. If nothing changes, restart your PC."
            );
            self.notify(ctx, text, None);
        }
    }

    /// Ends undo steps and saves the session once the user pauses.
    pub(super) fn settle(&mut self, ctx: &Context) {
        let (now, pointer_down) = ctx.input(|i| (i.time, i.pointer.any_down()));
        // A hidden window does not hear about the release.
        let pointer_down = pointer_down && !self.backend.is_hidden();
        if self.last_profile != self.model.session.profile {
            self.last_profile.clone_from(&self.model.session.profile);
            self.changed_at = now;
        }
        let idle = if pointer_down {
            0.0
        } else {
            now - self.changed_at
        };
        if idle > COMMIT_AFTER {
            self.model.commit();
        }
        if idle > SAVE_AFTER && now >= self.save_at {
            let result = self.model.save_session();
            if !self.report(
                ctx,
                tr("설정을 저장하지 못했습니다", "Couldn't save the settings"),
                result,
            ) {
                self.save_at = now + SAVE_RETRY;
            }
        }
    }

    pub(super) fn is_measuring(&self) -> bool {
        self.measuring.as_ref().is_some_and(Measuring::is_running)
    }

    pub(super) fn update_measuring(&mut self, ctx: &Context) {
        let games = &self.model.session.games;
        self.measuring.take_if(|m| !games.has(&m.program));
        if self.measuring.as_mut().is_some_and(Measuring::update) {
            // The player comes back later, so a message would be gone.
            self.page = Page::Games;
            self.notify(
                ctx,
                tr("게임 소리 측정이 끝났습니다", "Finished measuring the game"),
                None,
            );
        }
    }
}

/// The original sound, as loud as with the profile.
fn without_bands(profile: &Profile) -> Profile {
    Profile {
        preamp_db: profile.effective_preamp_db(),
        auto_preamp: false,
        leveling: 0.0,
        bands: Vec::new(),
    }
}
