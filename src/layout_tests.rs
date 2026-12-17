//! `KEY-10`, `PKG-13`: every button of every Steam Input layout presses the default keys of
//! its action (`keys::BINDINGS`), and the files are well formed.

use crate::keys::BINDINGS;
use std::collections::BTreeMap;

const LAYOUTS: [(&str, &str); 3] = [
    (
        "neptune",
        include_str!("../data/steam-input/jellybean_neptune.vdf"),
    ),
    (
        "xboxone",
        include_str!("../data/steam-input/jellybean_xboxone.vdf"),
    ),
    (
        "generic",
        include_str!("../data/steam-input/jellybean_generic.vdf"),
    ),
];

/// The Steam key names that press a GTK accelerator: `<Ctrl>Left` is two keys.
fn steam_keys(accel: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let mut rest = accel;
    while let Some(r) = rest.strip_prefix('<') {
        let (m, after) = r.split_once('>').unwrap();
        keys.push(
            match m {
                "Ctrl" => "LEFT_CONTROL",
                "Shift" => "LEFT_SHIFT",
                other => panic!("no Steam key for <{other}>"),
            }
            .to_owned(),
        );
        rest = after;
    }
    keys.push(match rest {
        "Return" => "RETURN".to_owned(),
        "Escape" => "ESCAPE".to_owned(),
        "Up" => "UP_ARROW".to_owned(),
        "Down" => "DOWN_ARROW".to_owned(),
        "Left" => "LEFT_ARROW".to_owned(),
        "Right" => "RIGHT_ARROW".to_owned(),
        "space" => "SPACE".to_owned(),
        k if k.starts_with('F') && k[1..].chars().all(|c| c.is_ascii_digit()) => k.to_owned(),
        k if k.len() == 1 => k.to_ascii_uppercase(),
        other => panic!("no Steam key for {other}"),
    });
    keys
}

/// "group/input" to the keys it presses, from the file's `key_press` lines.
fn presses(vdf: &str) -> BTreeMap<String, Vec<String>> {
    let (mut group, mut input) = (String::new(), String::new());
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut depth = 0i32;
    for line in vdf.lines() {
        let t = line.trim();
        match t {
            "{" => depth += 1,
            "}" => depth -= 1,
            _ => {}
        }
        let quoted: Vec<&str> = t.split('"').skip(1).step_by(2).collect();
        if quoted.first() == Some(&"id") && depth == 2 {
            group = quoted[1].to_owned();
        } else if depth == 3 && t.starts_with('"') && quoted.len() == 1 {
            input = quoted[0].to_owned();
            out.entry(format!("{group}/{input}")).or_default();
        } else if quoted.first() == Some(&"binding") {
            let key = quoted[1]
                .strip_prefix("key_press ")
                .expect("key_press only");
            out.entry(format!("{group}/{input}"))
                .or_default()
                .push(key.to_owned());
        }
    }
    assert_eq!(depth, 0, "braces balance");
    out
}

#[test]
fn each_button_presses_its_actions_default_keys() {
    let default = |action: &str| {
        let (_, _, _, keys) = BINDINGS.iter().find(|b| b.0 == action).unwrap();
        steam_keys(keys[0])
    };
    let wanted = [
        ("0/button_a", "accept"),
        ("0/button_b", "back"),
        ("0/button_x", "play-pause"),
        ("0/button_y", "options"),
        ("3/dpad_north", "up"),
        ("3/dpad_south", "down"),
        ("3/dpad_west", "left"),
        ("3/dpad_east", "right"),
        ("7/dpad_north", "up"),
        ("7/dpad_south", "down"),
        ("7/dpad_west", "left"),
        ("7/dpad_east", "right"),
        ("4/edge", "seek-back"),
        ("5/edge", "seek-forward"),
        ("6/button_menu", "menu"),
        ("6/button_escape", "back"),
        ("6/left_bumper", "previous"),
        ("6/right_bumper", "next"),
    ];
    for (name, vdf) in LAYOUTS {
        let got = presses(vdf);
        for (input, action) in wanted {
            assert_eq!(got[input], default(action), "{name}: {input} is {action}");
        }
        for (input, keys) in &got {
            let known = wanted.iter().any(|(i, _)| i == input);
            assert!(
                known || keys.is_empty(),
                "{name}: {input} binds keys the spec does not list"
            );
        }
        assert!(vdf.contains(&format!("\"controller_type\"\t\t\"controller_{name}\"")));
    }
}

#[test]
fn the_files_differ_only_in_their_controller_type() {
    let norm = |name: &str, vdf: &str| vdf.replace(&format!("controller_{name}"), "controller_X");
    let first = norm(LAYOUTS[0].0, LAYOUTS[0].1);
    for (name, vdf) in &LAYOUTS[1..] {
        assert_eq!(norm(name, vdf), first, "{name}");
    }
}
