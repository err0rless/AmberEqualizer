//! Keeps the audio path, the recordings and the saved files up to date.

use std::time::Duration;

use eq_audio::Mode;
use eq_audio::apo::Setup;

use super::*;

impl App {
    /// The chosen microphone, or the Windows default.
    pub(super) fn microphone(&self) -> Option<&Device> {
        let id = self.model.session.microphone.device.as_ref();
        self.microphones.iter().find(|d| match id {
            Some(id) => d.id == *id,
            None => d.is_default,
        })
    }

    /// The device that the user listens to.
    pub(super) fn output(&self) -> Option<&Device> {
        let session = &self.model.session;
        self.devices.iter().find(|d| match session.method {
            OutputMethod::Apo => d.is_default,
            OutputMethod::Relay => session.relay_output.as_ref() == Some(&d.id),
        })
    }

    /// Brings the audio path in line with the session.
    pub(super) fn sync_audio(&mut self, ctx: &Context) {
        // Before the first scan the microphone would seem to be missing.
        if self.devices.is_empty() && self.microphones.is_empty() {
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
        Applied {
            method: session.method,
            output: session.relay_output.clone(),
            enabled: session.enabled,
            // Dynamic bands judge the sound before everything else, so a recording
            // must not get anything of the equalizer.
            profile: if self.is_measuring() {
                Profile {
                    bands: Vec::new(),
                    ..Profile::flat()
                }
            } else if self.comparing {
                without_bands(&session.profile)
            } else {
                session.profile.clone()
            },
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
                profile: in_apo.then_some(&wanted.profile),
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
        self.microphones = self.backend.microphones();
        (self.mic_status, self.voice_status) = self.backend.mic_status();
        self.watch_setup(ctx);
        self.mic_input.update(self.mic_status.input_peak, 1.0, dt);
        self.mic_output.update(self.mic_status.output_peak, 1.0, dt);
        self.mic_unreached.take_if(|_| self.mic_status.streams > 0);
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
            Page::Microphone => self.mic_status.streams == 0 && !self.test.is_active(),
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
        ctx.request_repaint_after(interval);
    }

    /// Tells the user when Equalizer APO has been installed on a device.
    pub(super) fn watch_setup(&mut self, ctx: &Context) {
        let mut installed = None;
        for device in self.devices.iter().chain(&self.microphones) {
            let known = self.seen_without_apo.contains(&device.id);
            if !device.has_apo && !known {
                self.seen_without_apo.push(device.id.clone());
            } else if device.has_apo && known && !self.newly_set_up.contains(&device.id) {
                self.newly_set_up.push(device.id.clone());
                installed = Some(device.name.clone());
            }
        }
        if let Some(name) = installed {
            let text = format!("{name}에 설정했습니다. 변화가 없으면 PC를 재부팅하세요.");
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
            if !self.report(ctx, "설정을 저장하지 못했습니다", result) {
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
            self.notify(ctx, "게임 소리 측정이 끝났습니다", None);
        }
    }

    /// Continues recordings that run in the background.
    pub(super) fn update_recordings(&mut self, ctx: &Context) {
        let was_recording = self.test.is_recording();
        self.mic_reached |= was_recording && self.mic_status.streams > 0;
        let config = &self.model.session.microphone.voice;
        let problem = self.test.update(&mut *self.backend, config);
        if was_recording && !self.test.is_recording() && problem.is_none() {
            let expected = self.voice.is_some() && !self.mic_reached;
            let device = self.microphone().filter(|d| d.has_apo && expected);
            self.mic_unreached = device.map(|d| d.id.clone());
        }
        if let Some(problem) = problem {
            self.notify(ctx, problem, None);
        }

        let Some(result) = self.enrollment.as_mut().and_then(Enrollment::result) else {
            return;
        };
        self.enrollment = None;
        match result {
            Ok(print) => {
                let microphone = &mut self.model.session.microphone;
                microphone.voice.print = Some(print);
                microphone.voice.lock = true;
                // Nobody enrols without wanting to use it.
                microphone.enabled = true;
                self.dialog = None;
                self.notify(
                    ctx,
                    "내 목소리를 등록했습니다. 이제 다른 사람 목소리를 막습니다.",
                    None,
                );
            }
            Err(problem) => self.enroll_error = Some(problem),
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
