//! Rebindable keys. Gameplay systems ask `controls::key(Action::Jump)` instead of
//! naming a `KeyCode`, so a binding changed in Settings > Controls takes effect
//! everywhere at once. Bindings are saved in `settings.ron` as action -> key name
//! (only the ones that differ from the default).

use bevy::prelude::KeyCode;
use std::collections::BTreeMap;
use std::sync::RwLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Forward,
    Back,
    Left,
    Right,
    Jump,
    Sprint,
    Crouch,
    Use,
    Inventory,
    Skills,
    Map,
    Journal,
    Kick,
    DrawWeapon,
    Bedroll,
    Sleep,
    Fly,
    ThirdPerson,
}

impl Action {
    pub const ALL: [Action; 18] = [
        Action::Forward,
        Action::Back,
        Action::Left,
        Action::Right,
        Action::Jump,
        Action::Sprint,
        Action::Crouch,
        Action::Use,
        Action::Inventory,
        Action::Skills,
        Action::Map,
        Action::Journal,
        Action::Kick,
        Action::DrawWeapon,
        Action::Bedroll,
        Action::Sleep,
        Action::Fly,
        Action::ThirdPerson,
    ];

    /// The name saved in settings.ron.
    pub fn id(self) -> &'static str {
        match self {
            Action::Forward => "forward",
            Action::Back => "back",
            Action::Left => "left",
            Action::Right => "right",
            Action::Jump => "jump",
            Action::Sprint => "sprint",
            Action::Crouch => "crouch",
            Action::Use => "use",
            Action::Inventory => "inventory",
            Action::Skills => "skills",
            Action::Map => "map",
            Action::Journal => "journal",
            Action::Kick => "kick",
            Action::DrawWeapon => "draw_weapon",
            Action::Bedroll => "bedroll",
            Action::Sleep => "sleep",
            Action::Fly => "fly",
            Action::ThirdPerson => "third_person",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Action::Forward => "Forward",
            Action::Back => "Back",
            Action::Left => "Left",
            Action::Right => "Right",
            Action::Jump => "Jump / up",
            Action::Sprint => "Sprint",
            Action::Crouch => "Crouch / down",
            Action::Use => "Talk / use",
            Action::Inventory => "Inventory",
            Action::Skills => "Skills",
            Action::Map => "Map",
            Action::Journal => "Journal",
            Action::Kick => "Kick",
            Action::DrawWeapon => "Draw weapon",
            Action::Bedroll => "Bedroll",
            Action::Sleep => "Sleep",
            Action::Fly => "Fly (dev)",
            Action::ThirdPerson => "Third person",
        }
    }

    pub fn default_key(self) -> KeyCode {
        match self {
            Action::Forward => KeyCode::KeyW,
            Action::Back => KeyCode::KeyS,
            Action::Left => KeyCode::KeyA,
            Action::Right => KeyCode::KeyD,
            Action::Jump => KeyCode::Space,
            Action::Sprint => KeyCode::ShiftLeft,
            Action::Crouch => KeyCode::ControlLeft,
            Action::Use => KeyCode::KeyE,
            Action::Inventory => KeyCode::Tab,
            Action::Skills => KeyCode::KeyK,
            Action::Map => KeyCode::KeyM,
            Action::Journal => KeyCode::KeyJ,
            Action::Kick => KeyCode::KeyQ,
            Action::DrawWeapon => KeyCode::KeyR,
            Action::Bedroll => KeyCode::KeyB,
            Action::Sleep => KeyCode::KeyZ,
            Action::Fly => KeyCode::KeyF,
            Action::ThirdPerson => KeyCode::KeyP,
        }
    }

    fn index(self) -> usize {
        Action::ALL.iter().position(|a| *a == self).unwrap_or(0)
    }
}

/// Every action's key, in `Action::ALL` order.
pub type Bindings = [KeyCode; Action::ALL.len()];

pub fn defaults() -> Bindings {
    Action::ALL.map(Action::default_key)
}

static BOUND: RwLock<Option<Bindings>> = RwLock::new(None);

/// The key bound to an action now.
pub fn key(a: Action) -> KeyCode {
    BOUND.read().ok().and_then(|b| *b).map_or_else(|| a.default_key(), |b| b[a.index()])
}

/// Makes these the live bindings.
pub fn set(b: Bindings) {
    if let Ok(mut w) = BOUND.write() {
        *w = Some(b);
    }
}

/// Bindings from settings.ron's overrides; unknown actions or keys are ignored.
pub fn from_saved(saved: &BTreeMap<String, String>) -> Bindings {
    let mut b = defaults();
    for (i, a) in Action::ALL.iter().enumerate() {
        if let Some(k) = saved.get(a.id()).and_then(|n| key_from_name(n)) {
            b[i] = k;
        }
    }
    b
}

/// The overrides to save: only keys that differ from the default.
pub fn to_saved(b: &Bindings) -> BTreeMap<String, String> {
    Action::ALL
        .iter()
        .zip(b.iter())
        .filter(|(a, k)| a.default_key() != **k)
        .filter_map(|(a, k)| Some((a.id().to_string(), key_name(*k)?.to_string())))
        .collect()
}

/// Binds `k` to `a`; whatever action had `k` before takes `a`'s old key, so no
/// two actions share a key.
pub fn rebind(b: &mut Bindings, a: Action, k: KeyCode) {
    let i = a.index();
    if let Some(j) = b.iter().position(|x| *x == k) {
        b[j] = b[i];
    }
    b[i] = k;
}

const NAMES: &[(KeyCode, &str)] = &[
    (KeyCode::KeyA, "A"),
    (KeyCode::KeyB, "B"),
    (KeyCode::KeyC, "C"),
    (KeyCode::KeyD, "D"),
    (KeyCode::KeyE, "E"),
    (KeyCode::KeyF, "F"),
    (KeyCode::KeyG, "G"),
    (KeyCode::KeyH, "H"),
    (KeyCode::KeyI, "I"),
    (KeyCode::KeyJ, "J"),
    (KeyCode::KeyK, "K"),
    (KeyCode::KeyL, "L"),
    (KeyCode::KeyM, "M"),
    (KeyCode::KeyN, "N"),
    (KeyCode::KeyO, "O"),
    (KeyCode::KeyP, "P"),
    (KeyCode::KeyQ, "Q"),
    (KeyCode::KeyR, "R"),
    (KeyCode::KeyS, "S"),
    (KeyCode::KeyT, "T"),
    (KeyCode::KeyU, "U"),
    (KeyCode::KeyV, "V"),
    (KeyCode::KeyW, "W"),
    (KeyCode::KeyX, "X"),
    (KeyCode::KeyY, "Y"),
    (KeyCode::KeyZ, "Z"),
    (KeyCode::Digit0, "0"),
    (KeyCode::Digit1, "1"),
    (KeyCode::Digit2, "2"),
    (KeyCode::Digit3, "3"),
    (KeyCode::Digit4, "4"),
    (KeyCode::Digit5, "5"),
    (KeyCode::Digit6, "6"),
    (KeyCode::Digit7, "7"),
    (KeyCode::Digit8, "8"),
    (KeyCode::Digit9, "9"),
    (KeyCode::Space, "Space"),
    (KeyCode::Tab, "Tab"),
    (KeyCode::Enter, "Enter"),
    (KeyCode::Backspace, "Backspace"),
    (KeyCode::CapsLock, "Caps Lock"),
    (KeyCode::ShiftLeft, "Left Shift"),
    (KeyCode::ShiftRight, "Right Shift"),
    (KeyCode::ControlLeft, "Left Ctrl"),
    (KeyCode::ControlRight, "Right Ctrl"),
    (KeyCode::AltLeft, "Left Alt"),
    (KeyCode::AltRight, "Right Alt"),
    (KeyCode::SuperLeft, "Left Cmd"),
    (KeyCode::SuperRight, "Right Cmd"),
    (KeyCode::ArrowUp, "Up"),
    (KeyCode::ArrowDown, "Down"),
    (KeyCode::ArrowLeft, "Left"),
    (KeyCode::ArrowRight, "Right"),
    (KeyCode::Backquote, "`"),
    (KeyCode::Minus, "-"),
    (KeyCode::Equal, "="),
    (KeyCode::BracketLeft, "["),
    (KeyCode::BracketRight, "]"),
    (KeyCode::Backslash, "\\"),
    (KeyCode::Semicolon, ";"),
    (KeyCode::Quote, "'"),
    (KeyCode::Comma, ","),
    (KeyCode::Period, "."),
    (KeyCode::Slash, "/"),
    (KeyCode::Insert, "Insert"),
    (KeyCode::Delete, "Delete"),
    (KeyCode::Home, "Home"),
    (KeyCode::End, "End"),
    (KeyCode::PageUp, "Page Up"),
    (KeyCode::PageDown, "Page Down"),
    (KeyCode::Numpad0, "Num 0"),
    (KeyCode::Numpad1, "Num 1"),
    (KeyCode::Numpad2, "Num 2"),
    (KeyCode::Numpad3, "Num 3"),
    (KeyCode::Numpad4, "Num 4"),
    (KeyCode::Numpad5, "Num 5"),
    (KeyCode::Numpad6, "Num 6"),
    (KeyCode::Numpad7, "Num 7"),
    (KeyCode::Numpad8, "Num 8"),
    (KeyCode::Numpad9, "Num 9"),
];

/// A key's display (and saved) name; `None` for keys that can't be bound.
pub fn key_name(k: KeyCode) -> Option<&'static str> {
    NAMES.iter().find(|(c, _)| *c == k).map(|(_, n)| *n)
}

pub fn key_from_name(n: &str) -> Option<KeyCode> {
    NAMES.iter().find(|(_, m)| *m == n).map(|(c, _)| *c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rebinding_swaps_and_saves() {
        let mut b = defaults();
        rebind(&mut b, Action::Jump, KeyCode::KeyW);
        assert_eq!(b[Action::Jump.index()], KeyCode::KeyW);
        // Forward had W, so it takes Jump's old key.
        assert_eq!(b[Action::Forward.index()], KeyCode::Space);
        let saved = to_saved(&b);
        assert_eq!(saved.len(), 2);
        assert_eq!(from_saved(&saved), b);
        assert!(to_saved(&defaults()).is_empty());
        // Every default can be named, so it can be saved and shown.
        for a in Action::ALL {
            assert!(key_name(a.default_key()).is_some());
        }
    }
}
