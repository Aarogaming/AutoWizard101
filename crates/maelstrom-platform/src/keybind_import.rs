//! `keybind_import`: Read-only plain-text keybind importers for single-player
//! game configs (Minecraft `options.txt`, Skyrim `ControlMap_Custom.txt`) so
//! workspaces inherit actual player bindings without manual re-entry.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.input.keybind-import",
        inputs: &["game-config-text"],
        outputs: &["virtual-key-bindings"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Knowledge],
        publishes: &[],
    }],
    calls: &[],
};

use std::collections::BTreeMap;

/// Maps common GLFW / LWJGL / symbolic key tokens into Win32 Virtual-Key codes.
pub fn token_to_vk(token: &str) -> Option<u32> {
    let trimmed = token.trim();
    let stripped = trimmed
        .strip_prefix("key.keyboard.")
        .or_else(|| trimmed.strip_prefix("key."))
        .unwrap_or(trimmed);

    if stripped.len() == 1 {
        let ch = stripped.chars().next()?.to_ascii_uppercase();
        if ch.is_ascii_alphanumeric() {
            return Some(ch as u32);
        }
    }

    match stripped.to_ascii_lowercase().as_str() {
        "space" => Some(0x20),
        "escape" | "esc" => Some(0x1B),
        "enter" | "return" => Some(0x0D),
        "tab" => Some(0x09),
        "left.shift" | "lshift" => Some(0xA0),
        "right.shift" | "rshift" => Some(0xA1),
        "left.control" | "lctrl" => Some(0xA2),
        "right.control" | "rctrl" => Some(0xA3),
        "left.alt" | "lalt" => Some(0xA4),
        "right.alt" | "ralt" => Some(0xA5),
        "up" => Some(0x26),
        "down" => Some(0x28),
        "left" => Some(0x25),
        "right" => Some(0x27),
        // Legacy Minecraft LWJGL integer keycodes
        "17" => Some(0x57), // W
        "30" => Some(0x41), // A
        "31" => Some(0x53), // S
        "32" => Some(0x44), // D
        "57" => Some(0x20), // Space
        "18" => Some(0x45), // E
        "29" => Some(0xA2), // LCtrl
        "42" => Some(0xA0), // LShift
        _ => None,
    }
}

/// Parses Minecraft `options.txt` `key_key.*:<binding>` lines read-only into
/// logical action names (`MoveForward`, `Jump`, `OpenInventory`, etc.).
pub fn parse_minecraft_options(contents: &str) -> BTreeMap<String, u32> {
    let mut bindings = BTreeMap::new();
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let logical = match k.trim() {
            "key_key.forward" => "MoveForward",
            "key_key.back" => "MoveBackward",
            "key_key.left" => "MoveLeft",
            "key_key.right" => "MoveRight",
            "key_key.jump" => "Jump",
            "key_key.sneak" => "Sneak",
            "key_key.sprint" => "Sprint",
            "key_key.inventory" => "OpenInventory",
            "key_key.drop" => "DropItem",
            _ => continue,
        };
        if let Some(vk) = token_to_vk(v) {
            bindings.insert(logical.to_string(), vk);
        }
    }
    bindings
}

/// Parses Skyrim `ControlMap_Custom.txt` whitespace-delimited rows (`Action  0x11  ...`).
pub fn parse_skyrim_control_map(contents: &str) -> BTreeMap<String, u32> {
    let mut bindings = BTreeMap::new();
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with("//") || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(action) = parts.next() else {
            continue;
        };
        let Some(hex_code) = parts.next() else {
            continue;
        };
        if let Some(hex_digits) = hex_code
            .strip_prefix("0x")
            .or_else(|| hex_code.strip_prefix("0X"))
        {
            if let Ok(scancode) = u32::from_str_radix(hex_digits, 16) {
                bindings.insert(action.to_string(), scancode);
            }
        }
    }
    bindings
}

/// Bedrock option action -> logical action (same names as [`parse_minecraft_options`]).
const BEDROCK_ACTIONS: &[(&str, &str)] = &[
    ("forward", "MoveForward"),
    ("back", "MoveBackward"),
    ("left", "MoveLeft"),
    ("right", "MoveRight"),
    ("jump", "Jump"),
    ("sneak", "Sneak"),
    ("sprint", "Sprint"),
    ("inventory", "OpenInventory"),
    ("drop", "DropItem"),
    ("attack", "Attack"),
    ("use", "Interact"),
];

/// Parses Minecraft **Bedrock** `options.txt` `keyboard_type_0_key.<action>:<code>` lines.
///
/// Why: Bedrock does not use Java's `key_key.*` tokens. Positive codes are Win32 virtual keys;
/// negative codes are mouse buttons (-99 left, -98 right, -97 middle, returned as buttons 1-3).
/// Hand-seeded bindings were wrong here: the owner's file (2026-12-08) binds `sneak:17` (Ctrl)
/// and `sprint:16` (Shift), the reverse of the seeded pack. The file is evidence of the player's
/// setup, not proof the game reacts; packs still promote a binding on a measured effect.
pub fn parse_bedrock_options(
    contents: &str,
) -> BTreeMap<String, maelstrom_core::mimicry::BindingTrigger> {
    use maelstrom_core::mimicry::BindingTrigger;
    let mut bindings = BTreeMap::new();
    for line in contents.lines() {
        let Some((action, code)) = line
            .trim()
            .strip_prefix("keyboard_type_0_key.")
            .and_then(|r| r.split_once(':'))
        else {
            continue;
        };
        let Some(&(_, logical)) = BEDROCK_ACTIONS.iter().find(|(a, _)| *a == action) else {
            continue;
        };
        let trigger = match code.trim().parse::<i32>() {
            Ok(c) if (1..256).contains(&c) => BindingTrigger::Key(c as u32),
            Ok(-99) => BindingTrigger::MouseButton(1),
            Ok(-98) => BindingTrigger::MouseButton(2),
            Ok(-97) => BindingTrigger::MouseButton(3),
            _ => continue,
        };
        bindings.insert(logical.to_string(), trigger);
    }
    bindings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bedrock_options_as_the_owner_has_them() {
        use maelstrom_core::mimicry::BindingTrigger;
        // Lines as they appear in the owner's Bedrock options.txt (2026-12-08).
        let text = "ctrl_autojump_mouse:0\nkeyboard_type_0_key.attack:-99\nkeyboard_type_0_key.use:-98\n\
            keyboard_type_0_key.jump:32\nkeyboard_type_0_key.sneak:17\nkeyboard_type_0_key.sprint:16\n\
            keyboard_type_0_key.forward:87\nkeyboard_type_0_key.hotbar.1:49\nkeyboard_type_0_key.chat:abc\n";
        let b = parse_bedrock_options(text);
        assert_eq!(b["Sneak"], BindingTrigger::Key(17));
        assert_eq!(b["Sprint"], BindingTrigger::Key(16));
        assert_eq!(b["MoveForward"], BindingTrigger::Key(87));
        assert_eq!(b["Jump"], BindingTrigger::Key(32));
        assert_eq!(b["Attack"], BindingTrigger::MouseButton(1));
        assert_eq!(b["Interact"], BindingTrigger::MouseButton(2));
        // Unmapped actions (hotbar, chat) and junk codes are skipped.
        assert_eq!(b.len(), 6);
    }

    #[test]
    fn parses_minecraft_options_and_skyrim_control_map() {
        let mc = "fov:0.5\nkey_key.forward:key.keyboard.w\nkey_key.jump:key.keyboard.space\nkey_key.inventory:key.keyboard.e\n";
        let mc_map = parse_minecraft_options(mc);
        assert_eq!(mc_map.get("MoveForward"), Some(&0x57));
        assert_eq!(mc_map.get("Jump"), Some(&0x20));
        assert_eq!(mc_map.get("OpenInventory"), Some(&0x45));

        let skyrim = "// comment\nForward\t0x11\t0xff\nActivate\t0x12\t0xff\n";
        let sk_map = parse_skyrim_control_map(skyrim);
        assert_eq!(sk_map.get("Forward"), Some(&0x11));
        assert_eq!(sk_map.get("Activate"), Some(&0x12));
    }
}
