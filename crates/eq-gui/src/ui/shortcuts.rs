//! Rows for keys that work in all programs.

use eframe::egui::Ui;
use eq_audio::{Device, HotKey, KeyStatus, Shortcut};
use eq_core::tr;

use super::menus::{noted_choice, picker, separator as menu_line};
use super::page::{cell, heading, separator, switch_row};
use crate::model::Session;

pub fn name(shortcut: Shortcut) -> &'static str {
    match shortcut {
        Shortcut::Mute => tr("마이크 음소거", "Mute the microphone"),
        Shortcut::Noise => tr("소음 제거 켜기/끄기", "Noise removal on or off"),
        Shortcut::Equalizer => tr("이퀄라이저 켜기/끄기", "Equalizer on or off"),
        Shortcut::Output => tr("출력 장치 전환", "Switch the output device"),
    }
}

/// A list of keys for a shortcut. `title` names it for screen readers. Returns the key that
/// was chosen now.
pub fn key_picker(
    ui: &mut Ui,
    title: &str,
    shortcut: Shortcut,
    keys: &[Option<HotKey>; 4],
) -> Option<Option<HotKey>> {
    let mut choice = None;
    let current = keys[shortcut as usize];
    let off = tr("사용 안 함", "None");
    picker(ui, title, current.map_or(off, HotKey::name), 150.0, |ui| {
        for key in HotKey::ALL.into_iter().chain([shortcut.letter()]) {
            let owner = keys.iter().position(|k| *k == Some(key));
            let owner = owner.map(|i| Shortcut::ALL[i]).filter(|s| *s != shortcut);
            let is_extra = matches!(key, HotKey::F13 | HotKey::F14 | HotKey::F15 | HotKey::F16);
            let note = match owner {
                Some(owner) => name(owner),
                None if is_extra => tr("마우스 버튼에 지정", "For a mouse button"),
                None => "",
            };
            if noted_choice(ui, key.name(), note, current == Some(key)).clicked() {
                choice = Some(Some(key));
            }
        }
        menu_line(ui);
        if noted_choice(ui, off, "", current.is_none()).clicked() {
            choice = Some(None);
        }
    });
    choice.filter(|choice| *choice != current)
}

pub fn taken() -> &'static str {
    tr(
        "다른 프로그램이 이 키를 쓰고 있어 동작하지 않습니다. 다른 키를 고르세요.",
        "Another program uses this key, so it doesn't work. Choose another one.",
    )
}

/// All of them. Returns a key that was chosen now.
pub fn rows(
    ui: &mut Ui,
    session: &mut Session,
    status: &KeyStatus,
    devices: &[Device],
) -> Option<(Shortcut, Option<HotKey>)> {
    let keys = session.keys();
    let mut choice = None;
    for (i, shortcut) in Shortcut::ALL.into_iter().enumerate() {
        if i > 0 {
            separator(ui, 0.0);
        }
        let text = match shortcut {
            _ if status.taken.contains(&shortcut) => taken(),
            Shortcut::Mute => tr(
                "모든 앱에서 마이크를 끕니다. 확인음은 마이크 화면에서 정합니다.",
                "Turns your microphone off in all apps. Its sound is on the Mic page.",
            ),
            Shortcut::Noise => tr(
                "마이크는 켜 둔 채 소음 제거만 바꿉니다.",
                "Leaves the microphone on and only changes noise removal.",
            ),
            Shortcut::Equalizer => tr(
                "원래 소리와 바로 비교할 때도 쓸 수 있습니다.",
                "Also a quick way to compare with the original sound.",
            ),
            Shortcut::Output => tr(
                "누를 때마다 Windows의 기본 출력을 다음 장치로 바꿉니다.",
                "Each press makes the next device the default output of Windows.",
            ),
        };
        cell(ui, |ui| {
            let title = name(shortcut);
            heading(ui, title, text, |ui| {
                if let Some(key) = key_picker(ui, title, shortcut, &keys) {
                    choice = Some((shortcut, key));
                }
            });
        });
    }
    // With two there is nothing to decide.
    if keys[Shortcut::Output as usize].is_some() && devices.len() > 2 {
        separator(ui, 0.0);
        let count = devices.iter().filter(|d| session.shortcuts.has(d)).count();
        for device in devices {
            let mut on = session.shortcuts.has(device);
            let text = if on && count == 1 {
                tr(
                    "전환하려면 장치를 하나 더 켜세요.",
                    "Turn on another device to switch between them.",
                )
            } else if on {
                tr("단축키로 전환합니다.", "The key switches to it.")
            } else {
                tr("건너뜁니다.", "The key skips it.")
            };
            switch_row(ui, &mut on, &device.name, text);
            session.shortcuts.set(device, on);
        }
    }
    if keys[1..].iter().any(Option::is_some) {
        separator(ui, 0.0);
        switch_row(
            ui,
            &mut session.shortcuts.sound,
            tr("단축키 확인음", "Sound for these keys"),
            tr(
                "소음 제거, 이퀄라이저, 출력 장치를 바꿀 때 나만 들리는 짧은 소리가 납니다.",
                "A short sound that only you hear when a key changes noise removal, the equalizer or the output.",
            ),
        );
    }
    choice
}
