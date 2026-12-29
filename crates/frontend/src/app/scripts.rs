//! Lua scripts in the app: what they need from it (`Env`) and what they ask of it (`Wishes`).

#[allow(unused_imports)]
use super::*;
use crate::lua::{Env, Kind, Request};

impl App {
    pub(super) fn lua_env(&self) -> Env {
        let slots: Vec<Option<PathBuf>> = (1..=9).map(|n| self.state_path(n)).collect();
        let hash = self.rom_hash;
        Env {
            system: self.sys,
            game: self.cur_game.as_deref().map(stem).unwrap_or_default(),
            frame: self.frame_no,
            paused: self.paused,
            load_slot: Box::new(move |n| {
                let path = n.checked_sub(1).and_then(|i| slots.get(i as usize)).and_then(Option::as_ref).ok_or("slots go from 1 to 9")?;
                let bytes = std::fs::read(path).map_err(|e| format!("slot {n}: {e}"))?;
                state_payload(&bytes, hash).map(<[u8]>::to_vec)
            }),
        }
    }

    /// Scripts that wait with `emu.yield` go on even with the game paused.
    pub(super) fn lua_tick(&mut self) {
        if self.loaded && self.lua.wants_ticks() {
            let env = self.lua_env();
            self.lua.tick(self.core.as_mut(), &env);
            self.lua_wishes();
        }
    }

    pub(super) fn lua_event(&mut self, kind: Kind) {
        if self.lua.running() {
            let env = self.lua_env();
            self.lua.event(kind, self.core.as_mut(), &env);
            self.lua_wishes();
        }
    }

    pub(super) fn lua_stop_all(&mut self) {
        if self.lua.running() {
            let env = self.lua_env();
            self.lua.stop_all(self.core.as_mut(), &env);
            self.lua_wishes();
        }
    }

    pub(super) fn lua_wishes(&mut self) {
        let w = self.lua.wishes();
        for (slot, state) in w.save_slots {
            let Some(p) = self.state_path(slot) else { continue };
            if let Err(e) = self.write_state(&p, &state) {
                self.notify(trf("Save error: {error}", &[("error", &e)]));
            }
        }
        if w.reset {
            self.reset_game();
        }
        if w.state_loaded {
            self.state_was_loaded();
        }
        if let Some(p) = w.pause {
            self.paused = p;
        }
        if w.screenshot {
            self.screenshot();
        }
        if let Some(m) = w.message {
            self.notify(m);
        }
    }

    pub(super) fn lua_window(&mut self, ctx: &egui::Context) {
        for r in self.lua.show(ctx, &self.look, self.loaded) {
            let env = self.lua_env();
            match r {
                Request::Run(path) => self.lua.run(&path, self.core.as_mut(), &env),
                Request::Stop(path) => self.lua.stop(&path, self.core.as_mut(), &env),
            }
            self.lua_wishes();
        }
    }
}
