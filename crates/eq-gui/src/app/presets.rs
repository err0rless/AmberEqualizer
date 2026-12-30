//! What can be done with presets.

use super::toast::ToastUndo;
use super::*;

impl App {
    pub(super) fn save(&mut self, ctx: &Context) {
        if self.model.can_overwrite() {
            let result = self.step(Model::save);
            if self.report(ctx, tr("저장하지 못했습니다", "Couldn't save"), result) {
                self.notify(ctx, tr("저장했습니다", "Saved"), None);
            }
        } else if self.model.is_modified() {
            self.ask_for_name();
        }
    }

    pub(super) fn ask_for_name(&mut self) {
        let session = &self.model.session;
        self.open(Dialog::SaveAs(NewPreset {
            name: self.model.suggested_name(),
            profile: session.profile.clone(),
            output: session.outputs.owner().map(Into::into),
            game: session.game_of_sound().map(|g| g.program.clone()),
        }));
    }

    pub(super) fn save_new(&mut self, ctx: &Context, new: NewPreset) {
        let name = new.name.trim();
        let session = &self.model.session;
        let game = session.game_of_sound().map(|g| &g.program);
        let is_same_sound = game == new.game.as_ref()
            && (game.is_some() || session.outputs.owner() == new.output.as_deref());
        let result = if is_same_sound {
            self.step(|m| m.add_preset(name, new.profile))
        } else {
            self.model
                .store_preset(name, new.profile, new.game.is_none())
        };
        // Who tunes the sound of a game wants to have it the next time.
        let (id, result) = result;
        let games = &mut self.model.session.games;
        let game = new
            .game
            .and_then(|program: String| games.assign(&program, &id));
        let text = match game {
            Some(game) => tr!(
                "새 프리셋을 저장하고 {game}에 지정했습니다",
                "Saved the new preset for {game}"
            ),
            None => tr("새 프리셋을 저장했습니다", "Saved the new preset").into(),
        };
        if self.report(ctx, tr("저장하지 못했습니다", "Couldn't save"), result) {
            self.notify(ctx, text, None);
        }
    }

    pub(super) fn preset_action(&mut self, ctx: &Context, action: Action) {
        match action {
            Action::Select(id) => {
                let loses_edits = self.model.preset().is_some() && self.model.is_modified();
                self.step(|m| m.select_preset(&id));
                if loses_edits {
                    let undo = ToastUndo::Edit(self.model.revision());
                    self.notify(
                        ctx,
                        tr(
                            "저장하지 않은 변경을 취소했습니다",
                            "Discarded unsaved changes",
                        ),
                        Some(undo),
                    );
                } else {
                    // The way back to a deleted preset stays open.
                    self.toast
                        .take_if(|t| !matches!(t.undo, Some(ToastUndo::Deleted(_))));
                }
            }
            Action::New => self.ask_for_name(),
            Action::Import => {
                if let Some(path) = self.backend.pick_import() {
                    self.import(ctx, &path);
                }
            }
            Action::Rename(id) => {
                if let Some(preset) = self.model.library().get(&id) {
                    let name = preset.name.clone();
                    self.open(Dialog::Rename { id, name });
                }
            }
            Action::Duplicate(id) => {
                let result = self.step(|m| m.duplicate_preset(&id));
                self.report(ctx, tr("복제하지 못했습니다", "Couldn't duplicate"), result);
            }
            Action::Export(id) => self.export(ctx, &id),
            Action::Headphones => self.choose_headphones(),
            Action::Delete(id) => {
                let name = self.model.library().get(&id).map(|p| p.name.clone());
                let name = name.unwrap_or_default();
                let text = match self.step(|m| m.delete_preset(&id)) {
                    Ok(()) => tr!(
                        "'{name}' 프리셋을 삭제했습니다",
                        "Deleted the preset '{name}'"
                    ),
                    // It is tried again together with the settings.
                    Err(e) => tr!(
                        "'{name}' 프리셋을 삭제했지만 아직 파일에 저장하지 못했습니다: {e}",
                        "Deleted the preset '{name}', but couldn't save that yet: {e}"
                    ),
                };
                self.notify(ctx, text, Some(ToastUndo::Deleted(id)));
            }
        }
    }

    pub(super) fn undo(&mut self, ctx: &Context) {
        let result = self.model.undo();
        self.report(
            ctx,
            tr("실행 취소를 저장하지 못했습니다", "Couldn't save the undo"),
            result,
        );
    }

    pub(super) fn redo(&mut self, ctx: &Context) {
        let result = self.model.redo();
        self.report(
            ctx,
            tr("다시 실행을 저장하지 못했습니다", "Couldn't save the redo"),
            result,
        );
    }

    pub(super) fn import(&mut self, ctx: &Context, path: &Path) {
        let text = match std::fs::read(path) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(e) => {
                return self.notify(
                    ctx,
                    tr!("파일을 열지 못했습니다: {e}", "Couldn't open the file: {e}"),
                    None,
                );
            }
        };
        let Some(import) = eq_core::apo::parse(&text) else {
            return self.notify(
                ctx,
                tr(
                    "파일에 사용할 수 있는 필터가 없습니다",
                    "The file has no filters that can be used",
                ),
                None,
            );
        };
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let count = import.profile.bands.len();
        let result = self.step(|m| m.add_preset(&name, import.profile).1);
        if self.report(
            ctx,
            tr("프리셋을 저장하지 못했습니다", "Couldn't save the preset"),
            result,
        ) {
            let mut text = tr!("필터 {count}개를 가져왔습니다", "Imported filters: {count}");
            if import.skipped > 0 {
                text += &tr!(
                    " (지원하지 않는 {}줄 제외)",
                    " (unsupported lines skipped: {})",
                    import.skipped
                );
            }
            if import.limited > 0 {
                text += &tr!(
                    ". 값 {}개는 조절 범위를 넘어 원래와 다르게 들릴 수 있습니다",
                    ". Values limited to the range here: {}. It may sound different from the original",
                    import.limited
                );
            }
            self.notify(ctx, text, None);
        }
    }

    fn export(&mut self, ctx: &Context, id: &str) {
        let Some(preset) = self.model.library().get(id) else {
            return;
        };
        let name: String = preset
            .name
            .chars()
            .map(|c| if r#"\/:*?"<>|"#.contains(c) { '_' } else { c })
            .collect();
        let text = eq_core::apo::export(&preset.profile);
        if let Some(path) = self.backend.pick_export(&format!("{name}.txt")) {
            let result = std::fs::write(path, text);
            if self.report(ctx, tr("내보내지 못했습니다", "Couldn't export"), result) {
                self.notify(ctx, tr("내보냈습니다", "Exported"), None);
            }
        }
    }
}
