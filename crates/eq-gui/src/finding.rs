//! What the app has found out about the setup, and what the user can do about it.

use crate::app::Page;
use eq_core::tr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Good,
    Bad,
    /// Good to know, but no reason for silence.
    Note,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub verdict: Verdict,
    pub title: String,
    pub text: String,
    pub remedy: Option<Remedy>,
}

impl Finding {
    pub fn new(verdict: Verdict, title: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            verdict,
            title: title.into(),
            text: text.into(),
            remedy: None,
        }
    }

    pub fn with(self, remedy: Remedy) -> Self {
        Self {
            remedy: Some(remedy),
            ..self
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remedy {
    /// A dialog explains the setup.
    SetUp(Page),
    /// The same when there is nothing left to do in it.
    ShowSetup(Page),
    SwitchOn(Page),
    Retry,
    UseDefaultMicrophone,
    OpenSoundSettings,
    Quit,
}

impl Remedy {
    pub fn label(self) -> &'static str {
        match self {
            Self::SetUp(_) => tr("설정하기", "Set up"),
            Self::ShowSetup(_) => tr("설정 보기", "View setup"),
            Self::SwitchOn(_) => tr("켜기", "Turn on"),
            Self::Retry => tr("다시 시도", "Try again"),
            Self::UseDefaultMicrophone => tr("기본 마이크 사용", "Use default microphone"),
            Self::OpenSoundSettings => tr("소리 설정 열기", "Open sound settings"),
            Self::Quit => tr("종료", "Quit"),
        }
    }
}
