use larp_formats::gfx::{Contour, Edge, Point};

use super::{CAP_MARGIN_TWIPS, CELL_TWIPS, EmPoint};

pub(crate) struct Layer {
    pub(crate) color: [u8; 4],
    pub(crate) contours: Vec<Contour>,
}

pub(crate) fn icon(name: &str) -> Option<Vec<Layer>> {
    let svg = asset(name)?;
    let mut layers: Vec<Layer> = Vec::new();
    let mut rest = svg;
    while let Some(start) = rest.find("<path") {
        rest = rest.get(start..)?;
        let end = rest.find('>')?;
        let tag = rest.get(..=end)?;
        let data = attribute(tag, "d")?;
        let color = color(attribute(tag, "fill")?)?;
        let scale = f64::from(CELL_TWIPS - 2 * CAP_MARGIN_TWIPS) / 48.0;
        let contours = path(data)?
            .into_iter()
            .map(|contour| {
                contour.map(|[x, y]| Point {
                    x: ((x - 32.0) * scale + f64::from(CELL_TWIPS) / 2.0).round() as i32,
                    y: ((y - 32.0) * scale + f64::from(CELL_TWIPS) / 2.0).round() as i32,
                })
            })
            .collect::<Vec<_>>();
        if let Some(layer) = layers.iter_mut().find(|layer| layer.color == color) {
            layer.contours.extend(contours);
        } else {
            layers.push(Layer { color, contours });
        }
        rest = rest.get(end + 1..)?;
    }
    layers.sort_by_key(|layer| layer.color != [0xFF; 4]);
    (!layers.is_empty()).then_some(layers)
}

fn asset(name: &str) -> Option<&'static str> {
    Some(match name {
        "keyboard_a" => include_str!("kenney/keyboard_a.svg"),
        "keyboard_b" => include_str!("kenney/keyboard_b.svg"),
        "keyboard_c" => include_str!("kenney/keyboard_c.svg"),
        "keyboard_d" => include_str!("kenney/keyboard_d.svg"),
        "keyboard_e" => include_str!("kenney/keyboard_e.svg"),
        "keyboard_f" => include_str!("kenney/keyboard_f.svg"),
        "keyboard_g" => include_str!("kenney/keyboard_g.svg"),
        "keyboard_h" => include_str!("kenney/keyboard_h.svg"),
        "keyboard_i" => include_str!("kenney/keyboard_i.svg"),
        "keyboard_j" => include_str!("kenney/keyboard_j.svg"),
        "keyboard_k" => include_str!("kenney/keyboard_k.svg"),
        "keyboard_l" => include_str!("kenney/keyboard_l.svg"),
        "keyboard_m" => include_str!("kenney/keyboard_m.svg"),
        "keyboard_n" => include_str!("kenney/keyboard_n.svg"),
        "keyboard_o" => include_str!("kenney/keyboard_o.svg"),
        "keyboard_p" => include_str!("kenney/keyboard_p.svg"),
        "keyboard_q" => include_str!("kenney/keyboard_q.svg"),
        "keyboard_r" => include_str!("kenney/keyboard_r.svg"),
        "keyboard_s" => include_str!("kenney/keyboard_s.svg"),
        "keyboard_t" => include_str!("kenney/keyboard_t.svg"),
        "keyboard_u" => include_str!("kenney/keyboard_u.svg"),
        "keyboard_v" => include_str!("kenney/keyboard_v.svg"),
        "keyboard_w" => include_str!("kenney/keyboard_w.svg"),
        "keyboard_x" => include_str!("kenney/keyboard_x.svg"),
        "keyboard_y" => include_str!("kenney/keyboard_y.svg"),
        "keyboard_z" => include_str!("kenney/keyboard_z.svg"),
        "keyboard_0" => include_str!("kenney/keyboard_0.svg"),
        "keyboard_1" => include_str!("kenney/keyboard_1.svg"),
        "keyboard_2" => include_str!("kenney/keyboard_2.svg"),
        "keyboard_3" => include_str!("kenney/keyboard_3.svg"),
        "keyboard_4" => include_str!("kenney/keyboard_4.svg"),
        "keyboard_5" => include_str!("kenney/keyboard_5.svg"),
        "keyboard_6" => include_str!("kenney/keyboard_6.svg"),
        "keyboard_7" => include_str!("kenney/keyboard_7.svg"),
        "keyboard_8" => include_str!("kenney/keyboard_8.svg"),
        "keyboard_9" => include_str!("kenney/keyboard_9.svg"),
        "keyboard_alt" => include_str!("kenney/keyboard_alt.svg"),
        "keyboard_ctrl" => include_str!("kenney/keyboard_ctrl.svg"),
        "keyboard_backspace_icon" => include_str!("kenney/keyboard_backspace_icon.svg"),
        "keyboard_tab_icon" => include_str!("kenney/keyboard_tab_icon.svg"),
        "keyboard_return" => include_str!("kenney/keyboard_return.svg"),
        "keyboard_shift_icon" => include_str!("kenney/keyboard_shift_icon.svg"),
        "keyboard_capslock_icon" => include_str!("kenney/keyboard_capslock_icon.svg"),
        "keyboard_escape" => include_str!("kenney/keyboard_escape.svg"),
        "keyboard_space_icon" => include_str!("kenney/keyboard_space_icon.svg"),
        "keyboard_page_up" => include_str!("kenney/keyboard_page_up.svg"),
        "keyboard_page_down" => include_str!("kenney/keyboard_page_down.svg"),
        "keyboard_end" => include_str!("kenney/keyboard_end.svg"),
        "keyboard_home" => include_str!("kenney/keyboard_home.svg"),
        "keyboard_insert" => include_str!("kenney/keyboard_insert.svg"),
        "keyboard_delete" => include_str!("kenney/keyboard_delete.svg"),
        "keyboard_arrow_left" => include_str!("kenney/keyboard_arrow_left.svg"),
        "keyboard_arrow_right" => include_str!("kenney/keyboard_arrow_right.svg"),
        "keyboard_arrow_up" => include_str!("kenney/keyboard_arrow_up.svg"),
        "keyboard_arrow_down" => include_str!("kenney/keyboard_arrow_down.svg"),
        "keyboard_f1" => include_str!("kenney/keyboard_f1.svg"),
        "keyboard_f2" => include_str!("kenney/keyboard_f2.svg"),
        "keyboard_f3" => include_str!("kenney/keyboard_f3.svg"),
        "keyboard_f4" => include_str!("kenney/keyboard_f4.svg"),
        "keyboard_f5" => include_str!("kenney/keyboard_f5.svg"),
        "keyboard_f6" => include_str!("kenney/keyboard_f6.svg"),
        "keyboard_f7" => include_str!("kenney/keyboard_f7.svg"),
        "keyboard_f8" => include_str!("kenney/keyboard_f8.svg"),
        "keyboard_f9" => include_str!("kenney/keyboard_f9.svg"),
        "keyboard_f10" => include_str!("kenney/keyboard_f10.svg"),
        "keyboard_f11" => include_str!("kenney/keyboard_f11.svg"),
        "keyboard_f12" => include_str!("kenney/keyboard_f12.svg"),
        "keyboard_semicolon" => include_str!("kenney/keyboard_semicolon.svg"),
        "keyboard_equals" => include_str!("kenney/keyboard_equals.svg"),
        "keyboard_comma" => include_str!("kenney/keyboard_comma.svg"),
        "keyboard_minus" => include_str!("kenney/keyboard_minus.svg"),
        "keyboard_period" => include_str!("kenney/keyboard_period.svg"),
        "keyboard_slash_forward" => include_str!("kenney/keyboard_slash_forward.svg"),
        "keyboard_tilde" => include_str!("kenney/keyboard_tilde.svg"),
        "keyboard_bracket_open" => include_str!("kenney/keyboard_bracket_open.svg"),
        "keyboard_bracket_close" => include_str!("kenney/keyboard_bracket_close.svg"),
        "keyboard_slash_back" => include_str!("kenney/keyboard_slash_back.svg"),
        "keyboard_quote" => include_str!("kenney/keyboard_quote.svg"),
        "keyboard_asterisk" => include_str!("kenney/keyboard_asterisk.svg"),
        // Its keyboard_numpad_plus.svg, a narrow cap, on the cap of the other keys.
        "keyboard_plus_square" => include_str!("kenney/keyboard_plus_square.svg"),
        // Not in the pack: its mouse.svg made smaller, with arrows in its red.
        "mouse_move" => include_str!("kenney/mouse_move.svg"),
        "mouse_move_up" => include_str!("kenney/mouse_move_up.svg"),
        "mouse_move_down" => include_str!("kenney/mouse_move_down.svg"),
        "mouse_move_left" => include_str!("kenney/mouse_move_left.svg"),
        "mouse_move_right" => include_str!("kenney/mouse_move_right.svg"),
        "mouse_left" => include_str!("kenney/mouse_left.svg"),
        "mouse_right" => include_str!("kenney/mouse_right.svg"),
        "mouse_scroll" => include_str!("kenney/mouse_scroll.svg"),
        "mouse_scroll_vertical" => include_str!("kenney/mouse_scroll_vertical.svg"),
        "mouse_side_back" => include_str!("kenney/mouse_side_back.svg"),
        "mouse_side_forward" => include_str!("kenney/mouse_side_forward.svg"),
        "mouse_scroll_up" => include_str!("kenney/mouse_scroll_up.svg"),
        "mouse_scroll_down" => include_str!("kenney/mouse_scroll_down.svg"),
        _ => return None,
    })
}

fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let rest = tag.get(tag.find(name)? + name.len()..)?.trim_start();
    let rest = rest.strip_prefix('=')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    rest.get(..rest.find('"')?)
}

fn color(value: &str) -> Option<[u8; 4]> {
    let hex = value.strip_prefix('#')?;
    Some([
        u8::from_str_radix(hex.get(..2)?, 16).ok()?,
        u8::from_str_radix(hex.get(2..4)?, 16).ok()?,
        u8::from_str_radix(hex.get(4..6)?, 16).ok()?,
        0xFF,
    ])
}

#[derive(Clone, Copy)]
enum Token {
    Command(u8),
    Number(f64),
}

fn tokens(data: &str) -> Option<Vec<Token>> {
    let bytes = data.as_bytes();
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at].is_ascii_whitespace() || bytes[at] == b',' {
            at += 1;
            continue;
        }
        if bytes[at].is_ascii_alphabetic() {
            found.push(Token::Command(bytes[at]));
            at += 1;
            continue;
        }
        let start = at;
        if matches!(bytes[at], b'+' | b'-') {
            at += 1;
        }
        while at < bytes.len() && (bytes[at].is_ascii_digit() || bytes[at] == b'.') {
            at += 1;
        }
        if start == at {
            return None;
        }
        found.push(Token::Number(data.get(start..at)?.parse().ok()?));
    }
    Some(found)
}

fn path(data: &str) -> Option<Vec<Contour<EmPoint>>> {
    let tokens = tokens(data)?;
    let mut found = Vec::new();
    let mut current: Option<Contour<EmPoint>> = None;
    let mut at = 0;
    let mut command = 0;
    while at < tokens.len() {
        if let Token::Command(next) = tokens[at] {
            command = next;
            at += 1;
        }
        match command {
            b'M' => {
                if let Some(mut contour) = current.take() {
                    if contour
                        .edges
                        .last()
                        .is_none_or(|edge| edge.points()[1] != contour.start)
                    {
                        contour.edges.push(Edge::Line(contour.start));
                    }
                    found.push(contour);
                }
                let [Token::Number(x), Token::Number(y)] = *tokens.get(at..at + 2)? else {
                    return None;
                };
                let start = [x, y];
                current = Some(Contour {
                    start,
                    edges: Vec::new(),
                });
                at += 2;
                command = b'L';
            }
            b'L' => {
                let [Token::Number(x), Token::Number(y)] = *tokens.get(at..at + 2)? else {
                    return None;
                };
                current.as_mut()?.edges.push(Edge::Line([x, y]));
                at += 2;
            }
            b'Q' => {
                let [
                    Token::Number(cx),
                    Token::Number(cy),
                    Token::Number(x),
                    Token::Number(y),
                ] = *tokens.get(at..at + 4)?
                else {
                    return None;
                };
                current.as_mut()?.edges.push(Edge::Curve {
                    control: [cx, cy],
                    to: [x, y],
                });
                at += 4;
            }
            _ => return None,
        }
    }
    if let Some(mut contour) = current {
        if contour
            .edges
            .last()
            .is_none_or(|edge| edge.points()[1] != contour.start)
        {
            contour.edges.push(Edge::Line(contour.start));
        }
        found.push(contour);
    }
    (!found.is_empty()).then_some(found)
}

#[cfg(test)]
mod tests {
    use larp_formats::gfx::Contour;

    use super::{CAP_MARGIN_TWIPS, CELL_TWIPS, icon};

    #[test]
    fn key_vector_keeps_the_key_background_and_letter_cutout() {
        let layers = icon("keyboard_f").unwrap();
        assert_eq!(layers.len(), 1);
        assert_eq!(layers[0].contours.len(), 2);
        assert_eq!(layers[0].color, [0xFF; 4]);
        let points = layers[0]
            .contours
            .iter()
            .flat_map(Contour::points)
            .collect::<Vec<_>>();
        assert_eq!(
            (
                points.iter().map(|point| point.x).min(),
                points.iter().map(|point| point.x).max(),
            ),
            (Some(CAP_MARGIN_TWIPS), Some(CELL_TWIPS - CAP_MARGIN_TWIPS))
        );
    }

    #[test]
    fn space_key_fills_the_original_cap_bounds_without_exceeding_them() {
        let layers = icon("keyboard_space_icon").unwrap();
        let points = layers
            .iter()
            .flat_map(|layer| &layer.contours)
            .flat_map(Contour::points)
            .collect::<Vec<_>>();
        let bounds = (
            points.iter().map(|point| point.x).min(),
            points.iter().map(|point| point.x).max(),
            points.iter().map(|point| point.y).min(),
            points.iter().map(|point| point.y).max(),
        );
        assert_eq!(
            bounds,
            (
                Some(CAP_MARGIN_TWIPS),
                Some(CELL_TWIPS - CAP_MARGIN_TWIPS),
                Some(CAP_MARGIN_TWIPS),
                Some(CELL_TWIPS - CAP_MARGIN_TWIPS),
            )
        );
    }

    #[test]
    fn mouse_buttons_keep_their_distinct_vector_highlights() {
        let left = icon("mouse_left").unwrap();
        let right = icon("mouse_right").unwrap();
        assert_eq!(left.len(), 2);
        assert_eq!(right.len(), 2);
        assert_eq!(left[0].color, [0xFF; 4]);
        assert_eq!(right[0].color, [0xFF; 4]);
        assert_ne!(left[1].contours, right[1].contours);
    }
}
