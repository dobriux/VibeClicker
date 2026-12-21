//! Look and feel: colors, fonts and the custom widgets from the redesign
//! (cards, segmented controls, switches, key caps, target tiles, big buttons).

use egui::{
    Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Margin,
    Pos2, Rect, Response, RichText, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use std::sync::Arc;

// ---------------------------------------------------------------- palette

pub const BG: Color32 = Color32::from_rgb(0x0B, 0x0D, 0x11);
pub const CARD: Color32 = Color32::from_rgb(0x15, 0x18, 0x20);
pub const CARD_BORDER: Color32 = Color32::from_rgb(0x23, 0x27, 0x33);
pub const WELL: Color32 = Color32::from_rgb(0x0E, 0x10, 0x16);
pub const RAISED: Color32 = Color32::from_rgb(0x1B, 0x1F, 0x28);
pub const RAISED_BORDER: Color32 = Color32::from_rgb(0x34, 0x3A, 0x47);
pub const SELECTED: Color32 = Color32::from_rgb(0x26, 0x2B, 0x37);
pub const HOVER: Color32 = Color32::from_rgb(0x1A, 0x1E, 0x27);

pub const TEXT: Color32 = Color32::from_rgb(0xE8, 0xEA, 0xEE);
pub const TEXT_STRONG: Color32 = Color32::from_rgb(0xF2, 0xF4, 0xF7);
pub const TEXT_SOFT: Color32 = Color32::from_rgb(0xC9, 0xCE, 0xD6);
pub const TEXT_DIM: Color32 = Color32::from_rgb(0xB4, 0xBA, 0xC5);
pub const MUTED: Color32 = Color32::from_rgb(0x9A, 0xA1, 0xAD);
pub const FAINT: Color32 = Color32::from_rgb(0x7E, 0x85, 0x92);
pub const IDLE_DOT: Color32 = Color32::from_rgb(0x5C, 0x63, 0x70);

pub const ACCENT: Color32 = Color32::from_rgb(0x9B, 0xE1, 0x5D);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(0xB0, 0xEC, 0x78);
pub const ACCENT_TINT: Color32 = Color32::from_rgb(0x18, 0x20, 0x0F);
pub const ACCENT_TINT_TEXT: Color32 = Color32::from_rgb(0xDD, 0xF5, 0xC4);
pub const ACCENT_CARD: Color32 = Color32::from_rgb(0x15, 0x1C, 0x10);
pub const ACCENT_CARD_BORDER: Color32 = Color32::from_rgb(0x4E, 0x6B, 0x2E);
pub const ACCENT_CARD_TEXT: Color32 = Color32::from_rgb(0xA9, 0xB8, 0x9A);

pub const DANGER: Color32 = Color32::from_rgb(0xFF, 0x6B, 0x5B);
pub const DANGER_TEXT: Color32 = Color32::from_rgb(0xFF, 0x8A, 0x7A);
pub const DANGER_CARD: Color32 = Color32::from_rgb(0x1A, 0x14, 0x16);
pub const DANGER_CARD_BORDER: Color32 = Color32::from_rgb(0x5A, 0x2A, 0x26);
pub const DANGER_CARD_TEXT: Color32 = Color32::from_rgb(0xC9, 0xB9, 0xB7);

pub const DISABLED_FILL: Color32 = Color32::from_rgb(0x1E, 0x23, 0x29);

// ---------------------------------------------------------------- fonts

const SEMIBOLD: &str = "semibold";
const BOLD: &str = "bold";

pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(BOLD.into()))
}

pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

/// Use the Windows UI fonts (Segoe UI, Cascadia Mono / Consolas) when present,
/// falling back to egui's built-in fonts.
fn install_fonts(ctx: &egui::Context) {
    let mut defs = FontDefinitions::default();
    let fonts_dir = std::path::PathBuf::from(
        std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into()),
    )
    .join("Fonts");

    let mut load = |key: &str, files: &[&str]| -> Option<String> {
        for f in files {
            if let Ok(bytes) = std::fs::read(fonts_dir.join(f)) {
                defs.font_data
                    .insert(key.to_owned(), Arc::new(FontData::from_owned(bytes)));
                return Some(key.to_owned());
            }
        }
        None
    };
    let ui = load("ui", &["segoeui.ttf"]);
    let ui_semibold = load("ui-semibold", &["seguisb.ttf", "segoeuib.ttf"]);
    let ui_bold = load("ui-bold", &["segoeuib.ttf", "seguisb.ttf"]);
    let ui_mono = load("ui-mono", &["CascadiaMono.ttf", "consola.ttf"]);

    let base_prop = defs.families[&FontFamily::Proportional].clone();
    let base_mono = defs.families[&FontFamily::Monospace].clone();
    let chain = |first: Option<String>, second: Option<String>, base: &[String]| {
        first
            .into_iter()
            .chain(second)
            .chain(base.iter().cloned())
            .collect::<Vec<_>>()
    };
    defs.families.insert(
        FontFamily::Proportional,
        chain(ui.clone(), None, &base_prop),
    );
    defs.families.insert(
        FontFamily::Name(SEMIBOLD.into()),
        chain(ui_semibold, ui.clone(), &base_prop),
    );
    defs.families.insert(
        FontFamily::Name(BOLD.into()),
        chain(ui_bold, ui.clone(), &base_prop),
    );
    defs.families
        .insert(FontFamily::Monospace, chain(ui_mono, None, &base_mono));
    ctx.set_fonts(defs);
}

// ---------------------------------------------------------------- style

pub fn install(ctx: &egui::Context) {
    install_fonts(ctx);
    ctx.set_visuals(egui::Visuals::dark());
    ctx.global_style_mut(|style| {
        use egui::TextStyle;
        style.text_styles = [
            (TextStyle::Small, regular(11.0)),
            (TextStyle::Body, regular(13.5)),
            (TextStyle::Button, regular(13.5)),
            (TextStyle::Heading, bold(17.0)),
            (TextStyle::Monospace, mono(13.0)),
        ]
        .into();
        style.spacing.item_spacing = vec2(8.0, 10.0);
        style.spacing.interact_size = vec2(40.0, 34.0);
        style.spacing.button_padding = vec2(12.0, 6.0);
        style.spacing.slider_rail_height = 6.0;

        let v = &mut style.visuals;
        v.panel_fill = BG;
        v.window_fill = CARD;
        v.extreme_bg_color = WELL;
        v.faint_bg_color = CARD;
        v.override_text_color = None;
        v.hyperlink_color = ACCENT;
        v.selection.bg_fill = ACCENT;
        v.selection.stroke = Stroke::new(1.0, BG);
        v.slider_trailing_fill = true;
        let r = CornerRadius::same(8);
        for (w, fill, stroke, text) in [
            (&mut v.widgets.noninteractive, CARD, CARD_BORDER, TEXT_SOFT),
            (&mut v.widgets.inactive, WELL, CARD_BORDER, TEXT_STRONG),
            (&mut v.widgets.hovered, RAISED, RAISED_BORDER, TEXT_STRONG),
            (&mut v.widgets.active, SELECTED, ACCENT, TEXT_STRONG),
            (&mut v.widgets.open, SELECTED, RAISED_BORDER, TEXT_STRONG),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::new(1.0, stroke);
            w.fg_stroke = Stroke::new(1.0, text);
            w.corner_radius = r;
            w.expansion = 0.0;
        }
        v.widgets.inactive.bg_fill = SELECTED; // slider rail
    });
}

// ---------------------------------------------------------------- building blocks

pub struct CardLook {
    pub fill: Color32,
    pub border: Color32,
    pub title: Color32,
}

pub const CARD_PLAIN: CardLook = CardLook {
    fill: CARD,
    border: CARD_BORDER,
    title: MUTED,
};
pub const CARD_DANGER: CardLook = CardLook {
    fill: DANGER_CARD,
    border: DANGER_CARD_BORDER,
    title: DANGER_TEXT,
};
pub const CARD_ACCENT: CardLook = CardLook {
    fill: ACCENT_CARD,
    border: ACCENT_CARD_BORDER,
    title: ACCENT,
};

/// A rounded card. `title` is drawn as a small caps label; `aside` goes on its right.
pub fn card<R>(
    ui: &mut Ui,
    look: &CardLook,
    title: Option<&str>,
    aside: Option<RichText>,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    Frame::new()
        .fill(look.fill)
        .stroke(Stroke::new(1.0, look.border))
        .corner_radius(14)
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if title.is_some() || aside.is_some() {
                // A horizontal row is at least `interact_size.y` tall; keep the title row tight.
                let row_h = std::mem::replace(&mut ui.spacing_mut().interact_size.y, 16.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().interact_size.y = row_h;
                    if let Some(t) = title {
                        ui.label(caps(t, look.title));
                    }
                    if let Some(a) = aside {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(a);
                        });
                    }
                });
                ui.spacing_mut().interact_size.y = row_h;
            }
            add(ui)
        })
        .inner
}

pub fn caps(text: &str, color: Color32) -> RichText {
    RichText::new(text.to_uppercase())
        .font(semibold(11.0))
        .color(color)
        .extra_letter_spacing(0.9)
}

/// Segmented control. `width` = None uses all available width.
pub fn segmented<T: PartialEq + Copy>(
    ui: &mut Ui,
    value: &mut T,
    options: &[(T, &str)],
    width: Option<f32>,
) -> Response {
    let w = width.unwrap_or_else(|| ui.available_width());
    let (rect, mut response) = ui.allocate_exact_size(vec2(w, 38.0), Sense::hover());
    let painter = ui.painter_at(rect.expand(1.0));
    painter.rect_filled(rect, 10, WELL);
    painter.rect_stroke(rect, 10, Stroke::new(1.0, CARD_BORDER), StrokeKind::Inside);

    let inner = rect.shrink(3.0);
    let gap = 2.0;
    let n = options.len().max(1) as f32;
    let seg_w = (inner.width() - gap * (n - 1.0)) / n;
    let segments: Vec<(Rect, Response)> = (0..options.len())
        .map(|i| {
            let r = Rect::from_min_size(
                pos2(inner.left() + i as f32 * (seg_w + gap), inner.top()),
                vec2(seg_w, inner.height()),
            );
            (r, ui.interact(r, response.id.with(i), Sense::click()))
        })
        .collect();
    // Handle clicks before painting, so the new selection shows this frame.
    for ((opt, _), (_, resp)) in options.iter().zip(&segments) {
        if resp.clicked() && *value != *opt {
            *value = *opt;
            response.mark_changed();
        }
    }
    for ((opt, label), (r, resp)) in options.iter().zip(segments) {
        let on = *value == *opt;
        let fill = if on {
            SELECTED
        } else if resp.hovered() {
            HOVER
        } else {
            Color32::TRANSPARENT
        };
        painter.rect_filled(r, 7, fill);
        painter.text(
            r.center(),
            Align2::CENTER_CENTER,
            *label,
            if on { semibold(13.0) } else { regular(13.0) },
            if on { TEXT_STRONG } else { TEXT_DIM },
        );
    }
    response
}

/// A full-width row: label on the left, on/off switch on the right.
pub fn switch_row(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let p = ui.painter();
    p.text(
        rect.left_center(),
        Align2::LEFT_CENTER,
        label,
        regular(13.5),
        TEXT_SOFT,
    );
    let t = ui.ctx().animate_bool(resp.id, *on);
    let sw = Rect::from_min_size(
        pos2(rect.right() - 36.0, rect.center().y - 10.0),
        vec2(36.0, 20.0),
    );
    p.rect_filled(sw, 10, lerp_color(SELECTED, ACCENT, t));
    let knob_x = egui::lerp((sw.left() + 10.0)..=(sw.right() - 10.0), t);
    p.circle_filled(pos2(knob_x, sw.center().y), 8.0, lerp_color(MUTED, BG, t));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// Small key cap, e.g. "F6".
pub fn kbd(ui: &mut Ui, key: &str) {
    let galley = ui
        .painter()
        .layout_no_wrap(key.to_owned(), mono(11.0), TEXT_SOFT);
    let size = vec2(galley.size().x + 12.0, 20.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 5, RAISED);
    p.rect_stroke(rect, 5, Stroke::new(1.0, RAISED_BORDER), StrokeKind::Inside);
    p.galley(rect.center() - galley.size() / 2.0, galley, TEXT_SOFT);
}

/// A number field in the monospace font, with an optional unit after it.
pub fn number_field<N: egui::emath::Numeric>(
    ui: &mut Ui,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
    unit: &str,
    width: f32,
) -> Response {
    ui.scope(|ui| {
        ui.style_mut().override_font_id = Some(mono(13.0));
        let mut dv = egui::DragValue::new(value).range(range).speed(1.0);
        if !unit.is_empty() {
            dv = dv.suffix(format!(" {unit}"));
        }
        ui.add_sized([width, 34.0], dv)
    })
    .inner
}

/// Secondary button.
pub fn ghost_button(ui: &mut Ui, label: &str) -> Response {
    ui.add(ghost(label))
}

/// The secondary button as a widget, e.g. for a menu button.
pub fn ghost(label: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(label).font(regular(13.0)).color(TEXT))
        .fill(RAISED)
        .stroke(Stroke::new(1.0, RAISED_BORDER))
        .corner_radius(8)
        .min_size(vec2(0.0, 34.0))
}

/// A small square button with an icon (move up / down, remove).
pub fn icon_button(ui: &mut Ui, icon: Icon, tooltip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 34.0), Sense::click());
    let enabled = ui.is_enabled();
    let p = ui.painter();
    let fill = if enabled && resp.hovered() {
        HOVER
    } else {
        RAISED
    };
    p.rect_filled(rect, 7, fill);
    p.rect_stroke(rect, 7, Stroke::new(1.0, RAISED_BORDER), StrokeKind::Inside);
    let color = if !enabled {
        FAINT
    } else if icon == Icon::Remove && resp.hovered() {
        DANGER
    } else {
        TEXT_DIM
    };
    paint_icon(p, icon, rect.center(), 14.0, color);
    resp.on_hover_text(tooltip)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Cursor,
    Crosshair,
    Area,
    Play,
    Stop,
    Record,
    Download,
    Sequence,
    Up,
    Down,
    Remove,
}

pub fn paint_icon(p: &egui::Painter, icon: Icon, center: Pos2, size: f32, color: Color32) {
    let s = size / 24.0;
    let at = |x: f32, y: f32| center + vec2((x - 12.0) * s, (y - 12.0) * s);
    let stroke = Stroke::new(1.8 * s.max(0.75), color);
    match icon {
        Icon::Cursor => {
            p.add(Shape::closed_line(
                vec![at(5.0, 3.0), at(19.0, 11.0), at(13.0, 13.0), at(11.0, 19.0)],
                Stroke::new(2.0 * s.max(0.75), color),
            ));
        }
        Icon::Crosshair => {
            p.circle_stroke(center, 7.0 * s, stroke);
            for (a, b) in [
                ((12.0, 2.0), (12.0, 6.0)),
                ((12.0, 18.0), (12.0, 22.0)),
                ((2.0, 12.0), (6.0, 12.0)),
                ((18.0, 12.0), (22.0, 12.0)),
            ] {
                p.line_segment([at(a.0, a.1), at(b.0, b.1)], stroke);
            }
        }
        Icon::Area => {
            let pts = vec![
                at(4.0, 5.0),
                at(20.0, 5.0),
                at(20.0, 19.0),
                at(4.0, 19.0),
                at(4.0, 5.0),
            ];
            p.extend(Shape::dashed_line(&pts, stroke, 3.0 * s, 3.0 * s));
        }
        Icon::Play => {
            p.add(Shape::convex_polygon(
                vec![at(6.0, 4.0), at(20.0, 12.0), at(6.0, 20.0)],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Stop => {
            p.rect_filled(
                Rect::from_center_size(center, vec2(16.0 * s, 16.0 * s)),
                2,
                color,
            );
        }
        Icon::Record => {
            p.circle_filled(center, 6.0 * s, color);
        }
        Icon::Sequence => {
            let pts = [at(4.5, 17.0), at(11.0, 7.0), at(19.5, 15.0)];
            p.add(Shape::line(pts.to_vec(), stroke));
            for pt in pts {
                p.circle_filled(pt, 2.8 * s, color);
            }
        }
        Icon::Up | Icon::Down => {
            let (a, b) = if icon == Icon::Up {
                (15.0, 9.0)
            } else {
                (9.0, 15.0)
            };
            p.add(Shape::line(
                vec![at(6.0, a), at(12.0, b), at(18.0, a)],
                Stroke::new(2.0 * s.max(0.75), color),
            ));
        }
        Icon::Remove => {
            let st = Stroke::new(2.0 * s.max(0.75), color);
            p.line_segment([at(6.0, 6.0), at(18.0, 18.0)], st);
            p.line_segment([at(18.0, 6.0), at(6.0, 18.0)], st);
        }
        Icon::Download => {
            let st = Stroke::new(2.2 * s, color);
            p.line_segment([at(12.0, 4.0), at(12.0, 15.0)], st);
            p.add(Shape::line(
                vec![at(7.0, 10.0), at(12.0, 15.0), at(17.0, 10.0)],
                st,
            ));
            p.line_segment([at(5.0, 20.0), at(19.0, 20.0)], st);
        }
    }
}

/// The square app logo.
pub fn logo(ui: &mut Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    ui.painter().rect_filled(rect, 8, ACCENT);
    paint_icon(ui.painter(), Icon::Cursor, rect.center(), size * 0.6, BG);
}

/// One of the "where to click" tiles.
pub fn tile(ui: &mut Ui, selected: bool, icon: Icon, label: &str, width: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 64.0), Sense::click());
    let p = ui.painter();
    let (fill, border, text, icon_color) = if selected {
        (ACCENT_TINT, ACCENT, ACCENT_TINT_TEXT, ACCENT)
    } else if resp.hovered() {
        (HOVER, RAISED_BORDER, TEXT_DIM, TEXT_DIM)
    } else {
        (WELL, CARD_BORDER, TEXT_DIM, TEXT_DIM)
    };
    p.rect_filled(rect, 10, fill);
    p.rect_stroke(rect, 10, Stroke::new(1.0, border), StrokeKind::Inside);
    paint_icon(p, icon, rect.center() - vec2(0.0, 10.0), 18.0, icon_color);
    p.text(
        rect.center() + vec2(0.0, 13.0),
        Align2::CENTER_CENTER,
        label,
        regular(12.5),
        text,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BigLook {
    Primary,
    Danger,
    DangerOutline,
    Disabled,
}

/// The large action button: icon, label and the hotkey cap.
pub fn big_button(
    ui: &mut Ui,
    look: BigLook,
    icon: Option<Icon>,
    label: &str,
    key: Option<&str>,
    height: f32,
) -> bool {
    let sense = if look == BigLook::Disabled {
        Sense::hover()
    } else {
        Sense::click()
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), sense);
    let hovered = resp.hovered() && look != BigLook::Disabled;
    let (fill, border, fg, cap_fill, cap_border) = match look {
        BigLook::Primary => (
            if hovered { ACCENT_HOVER } else { ACCENT },
            None,
            BG,
            Color32::from_black_alpha(36),
            None,
        ),
        BigLook::Danger => (
            if hovered { DANGER_TEXT } else { DANGER },
            None,
            BG,
            Color32::from_black_alpha(36),
            None,
        ),
        BigLook::DangerOutline => (
            if hovered {
                Color32::from_rgb(0x2A, 0x18, 0x1A)
            } else {
                Color32::TRANSPARENT
            },
            Some(DANGER),
            DANGER_TEXT,
            Color32::from_rgb(0x24, 0x18, 0x1A),
            Some(DANGER_CARD_BORDER),
        ),
        BigLook::Disabled => (
            DISABLED_FILL,
            None,
            FAINT,
            Color32::TRANSPARENT,
            Some(RAISED_BORDER),
        ),
    };
    let p = ui.painter();
    let radius = if height >= 50.0 { 12 } else { 10 };
    p.rect_filled(rect, radius, fill);
    if let Some(b) = border {
        p.rect_stroke(rect, radius, Stroke::new(1.0, b), StrokeKind::Inside);
    }

    let font = bold(if height >= 50.0 { 15.0 } else { 14.0 });
    let text = p.layout_no_wrap(label.to_owned(), font, fg);
    let cap = key.map(|k| p.layout_no_wrap(k.to_owned(), mono(11.0), fg));
    let cap_size = cap
        .as_ref()
        .map_or(Vec2::ZERO, |c| c.size() + vec2(12.0, 4.0));
    let icon_w = if icon.is_some() { 14.0 } else { 0.0 };
    let gap = 10.0;
    let total = icon_w
        + if icon.is_some() { gap } else { 0.0 }
        + text.size().x
        + if cap.is_some() { gap + cap_size.x } else { 0.0 };
    let mut x = rect.center().x - total / 2.0;
    let cy = rect.center().y;
    if let Some(icon) = icon {
        paint_icon(p, icon, pos2(x + icon_w / 2.0, cy), icon_w, fg);
        x += icon_w + gap;
    }
    p.galley(pos2(x, cy - text.size().y / 2.0), text.clone(), fg);
    x += text.size().x + gap;
    if let Some(cap) = cap {
        let cap_rect = Rect::from_min_size(pos2(x, cy - cap_size.y / 2.0), cap_size);
        p.rect_filled(cap_rect, 5, cap_fill);
        if let Some(b) = cap_border {
            p.rect_stroke(cap_rect, 5, Stroke::new(1.0, b), StrokeKind::Inside);
        }
        p.galley(cap_rect.min + vec2(6.0, 2.0), cap, fg);
    }

    resp.on_hover_cursor(if look == BigLook::Disabled {
        egui::CursorIcon::Default
    } else {
        egui::CursorIcon::PointingHand
    })
    .clicked()
}

/// Colored dot plus text, used for the header status.
pub fn status_dot(ui: &mut Ui, color: Color32, text: &str, text_color: Color32, glow: bool) {
    ui.label(RichText::new(text).font(semibold(12.0)).color(text_color));
    let (rect, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
    if glow {
        ui.painter()
            .circle_filled(rect.center(), 6.0, color.gamma_multiply(0.25));
    }
    ui.painter().circle_filled(rect.center(), 4.0, color);
}

/// A key cap you can click (hotkey rebinding). `waiting` highlights it.
pub fn key_button(ui: &mut Ui, label: &str, waiting: bool) -> Response {
    let (fill, stroke, color) = if waiting {
        (ACCENT_TINT, ACCENT, ACCENT_TINT_TEXT)
    } else {
        (RAISED, RAISED_BORDER, TEXT_STRONG)
    };
    ui.add(
        egui::Button::new(RichText::new(label).font(mono(12.0)).color(color))
            .fill(fill)
            .stroke(Stroke::new(1.0, stroke))
            .corner_radius(6)
            .min_size(vec2(56.0, 28.0)),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}
