//! The colour and repaint rules of the labels over the trucks, ported from OpenMTM2 `src/render/name-tag-style.js`
//! (its scale is `super::gauges::name_tag_scale`, its transparency `crate::options_lists::name_transparency`): an
//! extension's colour owns every line of a label; a line may be coloured pieces (a name and a figure in its own
//! colour).

/// The ordinary lines' colours: the driver, then the truck under it (`NAME_COLOURS`).
pub const NAME_COLOURS: [&str; 2] = ["#ffffff", "#e8231c"];

/// Line `line`'s colour: an extension colour owns every line, otherwise the ordinary per-line colours apply
/// (`nameTagLineColour`).
pub fn name_tag_line_colour(line: usize, extension_colour: &str) -> &str {
    if extension_colour.is_empty() {
        NAME_COLOURS[line.min(NAME_COLOURS.len() - 1)]
    } else {
        extension_colour
    }
}

/// A piece of a label's line: its text and its own colour (empty: the line's).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub text: String,
    pub color: String,
}

/// A line as one piece (`linePieces` of a string).
pub fn line_pieces(text: &str) -> Vec<Piece> {
    vec![Piece { text: text.to_string(), color: String::new() }]
}

/// The key that repaints a label when its words or its colours change (`nameTagPaintKey`).
pub fn name_tag_paint_key(lines: &[Vec<Piece>], extension_colour: &str) -> String {
    let body: Vec<String> = lines.iter().map(|l| l.iter().map(|p| format!("{}\u{1}{}", p.color, p.text)).collect::<Vec<_>>().join("\u{2}")).collect();
    format!("{extension_colour}\0{}", body.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/name-tag-style.test.mjs "an extension colour repaints every line of a truck name tag"
    #[test]
    fn an_extension_colour_repaints_every_line() {
        assert_eq!(name_tag_line_colour(0, ""), NAME_COLOURS[0]);
        assert_eq!(name_tag_line_colour(1, ""), NAME_COLOURS[1]);
        assert_eq!(name_tag_line_colour(0, "#2979ff"), "#2979ff");
        assert_eq!(name_tag_line_colour(1, "#2979ff"), "#2979ff");
        let lines = vec![line_pieces("Driver"), line_pieces("Truck")];
        assert_ne!(name_tag_paint_key(&lines, "#2979ff"), name_tag_paint_key(&lines, "#e8231c"));
    }

    // tests/name-tag-style.test.mjs "a name tag's line can be coloured pieces: a name and a figure in its own colour"
    #[test]
    fn a_line_can_be_coloured_pieces() {
        assert_eq!(line_pieces("Bob"), [Piece { text: "Bob".into(), color: String::new() }]);
        let piece = |t: &str, c: &str| Piece { text: t.into(), color: c.into() };
        assert_ne!(
            name_tag_paint_key(&[vec![piece("Bob ", ""), piece("40%", "#f2d22e")]], ""),
            name_tag_paint_key(&[vec![piece("Bob ", ""), piece("40%", "#ff3b30")]], "")
        );
    }

    // tests/name-tag-style.test.mjs "the names' transparency is 0 (solid) when unset and held to its range"
    #[test]
    fn the_names_transparency_is_held_to_its_range() {
        use crate::options_lists::{name_transparency, NAME_TRANSPARENCY_MAX};
        assert_eq!(name_transparency(f64::NAN), 0.0);
        assert_eq!(name_transparency(0.5), 0.5);
        assert_eq!(name_transparency(-2.0), 0.0);
        assert_eq!(name_transparency(3.0), NAME_TRANSPARENCY_MAX);
    }
}
