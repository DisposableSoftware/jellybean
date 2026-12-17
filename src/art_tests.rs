//! `PKG-12`: the Steam artwork has Steam's sizes, the logo has an alpha channel, and the
//! drawings use only Catppuccin mocha colours.

const MOCHA: &[&str] = &[
    "#f5e0dc", "#f2cdcd", "#f5c2e7", "#cba6f7", "#f38ba8", "#eba0ac", "#fab387", "#f9e2af",
    "#a6e3a1", "#94e2d5", "#89dceb", "#74c7ec", "#89b4fa", "#b4befe", "#cdd6f4", "#bac2de",
    "#a6adc8", "#9399b2", "#7f849c", "#6c7086", "#585b70", "#45475a", "#313244", "#1e1e2e",
    "#181825", "#11111b",
];

/// Width, height and colour type from a PNG's IHDR chunk.
fn ihdr(png: &[u8]) -> (u32, u32, u8) {
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let be = |i: usize| u32::from_be_bytes(png[i..i + 4].try_into().unwrap());
    (be(16), be(20), png[25])
}

#[test]
fn steam_art_sizes() {
    let sizes = [
        (
            &include_bytes!("../data/steam/portrait.png")[..],
            (600, 900),
        ),
        (&include_bytes!("../data/steam/wide.png")[..], (920, 430)),
        (&include_bytes!("../data/steam/hero.png")[..], (1920, 620)),
        (&include_bytes!("../data/steam/icon.png")[..], (256, 256)),
    ];
    for (png, (w, h)) in sizes {
        let (pw, ph, _) = ihdr(png);
        assert_eq!((pw, ph), (w, h));
    }
    let (w, h, colour) = ihdr(include_bytes!("../data/steam/logo.png"));
    assert!(w <= 1280 && h <= 720, "Steam's logo limit");
    assert!(colour == 6 || colour == 4, "the logo has an alpha channel");
}

#[test]
fn steam_art_uses_only_mocha() {
    let svgs = [
        include_str!("../data/steam/portrait.svg"),
        include_str!("../data/steam/wide.svg"),
        include_str!("../data/steam/hero.svg"),
        include_str!("../data/steam/logo.svg"),
        include_str!("../data/io.github.DisposableSoftware.Jellybean.svg"),
    ];
    for svg in svgs {
        for (i, _) in svg.match_indices("#") {
            let colour = &svg[i..i + 7];
            assert!(MOCHA.contains(&colour), "{colour} is not Catppuccin mocha");
        }
    }
}
