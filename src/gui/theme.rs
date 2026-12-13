//! Shared interface fonts, colors, and widget styling. Painting colors stay in the document model.
use std::sync::Arc;

use super::colors::color_for_flag;
use crate::{tf2::lobby::player_attribute_description, tf2bd::models::PlayerAttribute};
use eframe::egui::{
    self, Color32, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle,
    class::{ClassName, HasClasses as _},
    theme::{DefaultStyle, StyleProvider},
    widget_style::{ButtonStyle, CheckboxStyle, SeparatorStyle, StyleArgs, WidgetState},
};

const INTER_REGULAR: &[u8] = include_bytes!("../../assets/fonts/inter/Inter-Regular.ttf");
const INTER_SEMIBOLD: &[u8] = include_bytes!("../../assets/fonts/inter/Inter-SemiBold.ttf");
const NOTO_SANS_SYMBOLS_2: &[u8] =
    include_bytes!("../../assets/fonts/noto-sans-symbols-2/NotoSansSymbols2-Regular.ttf");
const NOTO_EMOJI: &[u8] = include_bytes!("../../assets/fonts/noto-emoji/NotoEmoji[wght].ttf");
const JETBRAINS_MONO_MEDIUM: &[u8] =
    include_bytes!("../../assets/fonts/jetbrains-mono/JetBrainsMono-Medium.ttf");

pub const PANEL: Color32 = Color32::from_rgb(0x36, 0x31, 0x2B);
pub(super) const CARD_FILL: Color32 = Color32::from_rgb(0x41, 0x3C, 0x36);
pub(super) const TITLE_BAR: Color32 = Color32::from_rgb(0x26, 0x21, 0x1B);
pub(super) const TABLE_ROW_SELF: Color32 = Color32::from_rgb(0x5F, 0x57, 0x4F);
pub(super) const TABLE_ROW_LIGHT: Color32 = Color32::from_rgb(0x41, 0x3C, 0x36);
pub(super) const TABLE_ROW_DARK: Color32 = Color32::from_rgb(0x2E, 0x29, 0x23);
const POPUP: Color32 = PANEL;
const MENU_FILL: Color32 = Color32::from_rgb(0x43, 0x3E, 0x39);
pub(super) const KEYCAP_FACE: Color32 = Color32::from_rgb(0x57, 0x50, 0x49);
pub(super) const KEYCAP_BASE: Color32 = Color32::from_rgb(0x35, 0x30, 0x2B);
pub(super) const KEYCAP_BORDER: Color32 = Color32::from_rgb(0x75, 0x6D, 0x62);
pub(super) const KEYCAP_TEXT: Color32 = Color32::from_rgb(0xF0, 0xEC, 0xE7);
pub(super) const SHORTCUT_SEPARATOR: Color32 = Color32::from_rgb(0xCC, 0xC4, 0xBA);
pub const CONTROL: Color32 = Color32::from_gray(49);
pub(super) const CHECKBOX_SIZE: f32 = 14.0;
pub(super) const COLORED_CHECKBOX_SIZE: f32 = 18.0;
const PLAYER_FLAG_CLASSES: [(PlayerAttribute, &str); 6] = [
    (PlayerAttribute::Cool, "tf2monitor:flag_cool"),
    (PlayerAttribute::Cheater, "tf2monitor:flag_cheater"),
    (PlayerAttribute::Bot, "tf2monitor:flag_bot"),
    (PlayerAttribute::Suspicious, "tf2monitor:flag_suspicious"),
    (PlayerAttribute::Toxic, "tf2monitor:flag_toxic"),
    (PlayerAttribute::Exploiter, "tf2monitor:flag_exploiter"),
];
const SECONDARY_BUTTON: ClassName = ClassName::from_static("tf2monitor:secondary_button");
const DISCLOSURE_BUTTON: ClassName = ClassName::from_static("tf2monitor:disclosure_button");
const TAB_BUTTON: ClassName = ClassName::from_static("tf2monitor:tab_button");
pub(super) const CHECKMARK_SIZE: f32 = 8.0;
pub(super) const CHECKMARK_STROKE: Stroke = Stroke {
    width: 1.5,
    color: Color32::WHITE,
};
const ACCENT: Color32 = Color32::from_rgb(55, 142, 240);
const BUTTON: Color32 = Color32::from_rgb(29, 86, 153);
pub const HOVER: Color32 = Color32::from_rgb(42, 118, 202);
const PRESSED: Color32 = Color32::from_rgb(23, 69, 125);
pub const BORDER: Color32 = Color32::from_gray(66);
const SEPARATOR: Color32 = Color32::from_gray(100);
pub(super) const TEXT: Color32 = Color32::from_gray(230);
const MUTED_TEXT: Color32 = Color32::from_gray(166);
pub const SELECTION: Color32 = Color32::from_rgb(36, 104, 180);
const ERROR: Color32 = Color32::from_rgb(242, 132, 132);
const TOOLTIP_BACKGROUND: Color32 = Color32::from_rgb(240, 232, 211);
const TOOLTIP_TEXT: Color32 = Color32::from_rgb(48, 44, 35);
const TOOLTIP_BORDER: Color32 = Color32::from_rgb(184, 171, 139);
pub(super) const IMAGE_BACKGROUND: Color32 = Color32::from_gray(38);
pub(super) const IMAGE_BORDER: Color32 = Color32::from_gray(125);

pub(super) enum PanelEdge {
    Top,
    Bottom,
    Left,
}

/// Draw inside the panel so adjacent panel backgrounds cannot clip the separator.
pub(super) fn panel_separator(ctx: &egui::Context, response: &egui::Response, edge: PanelEdge) {
    let rect = response.rect;
    let pixels_per_point = ctx.pixels_per_point();
    let pixel = 1.0 / pixels_per_point;
    let mut line = egui::Rect::from_min_max(
        egui::pos2(
            (rect.min.x * pixels_per_point).ceil() / pixels_per_point,
            (rect.min.y * pixels_per_point).ceil() / pixels_per_point,
        ),
        egui::pos2(
            (rect.max.x * pixels_per_point).floor() / pixels_per_point,
            (rect.max.y * pixels_per_point).floor() / pixels_per_point,
        ),
    );
    match edge {
        PanelEdge::Top => line.max.y = line.min.y + pixel,
        PanelEdge::Bottom => line.min.y = line.max.y - pixel,
        PanelEdge::Left => line.max.x = line.min.x + pixel,
    }
    ctx.layer_painter(response.layer_id)
        .rect_filled(line, 0.0, BORDER);
}

pub(crate) fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    for (name, data) in [
        ("Inter", INTER_REGULAR),
        ("Noto Sans Symbols 2", NOTO_SANS_SYMBOLS_2),
        ("Noto Emoji", NOTO_EMOJI),
        ("Inter Semibold", INTER_SEMIBOLD),
        ("JetBrains Mono Medium", JETBRAINS_MONO_MEDIUM),
    ] {
        fonts
            .font_data
            .insert(name.into(), Arc::new(FontData::from_static(data)));
    }
    // Put symbols and emoji after Inter (inserted below), and after Hack
    // in the monospace family, ahead of egui's older fallback fonts.
    for (family, index) in [(FontFamily::Proportional, 0), (FontFamily::Monospace, 1)] {
        fonts.families.entry(family).or_default().splice(
            index..index,
            ["Noto Sans Symbols 2".into(), "Noto Emoji".into()],
        );
    }
    let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
    proportional.insert(0, "Inter".into());
    let mut semibold = proportional.clone();
    semibold.insert(0, "Inter Semibold".into());
    fonts
        .families
        .insert(FontFamily::Name("Inter Semibold".into()), semibold);
    let mut shortcut = fonts.families[&FontFamily::Monospace].clone();
    shortcut.insert(0, "JetBrains Mono Medium".into());
    fonts
        .families
        .insert(FontFamily::Name("JetBrains Mono Medium".into()), shortcut);
    ctx.set_fonts(fonts);

    let mut style = egui::Style {
        text_styles: [
            (TextStyle::Small, FontId::proportional(11.0)),
            (TextStyle::Body, FontId::proportional(13.0)),
            (TextStyle::Button, FontId::proportional(13.0)),
            (TextStyle::Heading, heading_font()),
            (TextStyle::Monospace, FontId::monospace(12.0)),
        ]
        .into(),
        ..Default::default()
    };
    style.spacing.item_spacing = egui::vec2(8.0, 7.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.interact_size = egui::vec2(28.0, 28.0);
    style.spacing.menu_margin = egui::Margin::same(6);
    style.spacing.window_margin = egui::Margin::same(24);
    style.spacing.slider_width = 140.0;
    style.spacing.icon_width = 14.0;
    style.spacing.scroll = egui::style::ScrollStyle::floating();

    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = PANEL;
    visuals.window_fill = POPUP;
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.extreme_bg_color = Color32::from_gray(26);
    visuals.faint_bg_color = Color32::from_gray(40);
    visuals.code.bg_color = CONTROL;
    visuals.text_edit_bg_color = Some(Color32::from_gray(24));
    visuals.override_text_color = None;
    visuals.weak_text_color = Some(MUTED_TEXT);
    visuals.error_fg_color = ERROR;
    visuals.hyperlink_color = ACCENT;
    visuals.selection.bg_fill = SELECTION;
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.menu_corner_radius = egui::CornerRadius::same(6);
    visuals.window_corner_radius = egui::CornerRadius::same(8);
    visuals.popup_shadow = egui::Shadow {
        offset: [0, 5],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(110),
    };
    visuals.window_shadow = egui::Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha(110),
    };
    visuals.slider_trailing_fill = true;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    for (widget, background) in [
        (&mut visuals.widgets.inactive, CONTROL),
        (&mut visuals.widgets.hovered, HOVER),
        (&mut visuals.widgets.active, PRESSED),
        (&mut visuals.widgets.open, HOVER),
    ] {
        widget.bg_fill = background;
        widget.weak_bg_fill = background;
        widget.bg_stroke = Stroke::new(1.0_f32, BORDER);
        widget.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
        widget.corner_radius = egui::CornerRadius::same(4);
        widget.expansion = 0.0;
    }
    // Button backgrounds use weak_bg_fill; input fields keep their neutral fill.
    // The menu style clears this resting fill, retaining blue only on hover/open.
    visuals.widgets.inactive.weak_bg_fill = BUTTON;
    // egui also uses this fill for the active floating window's title bar.
    visuals.widgets.open.weak_bg_fill = TITLE_BAR;
    style.visuals = visuals;
    // Keep the painting workspace neutral and consistent across OS appearances.
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.set_style_of(egui::Theme::Dark, style);
    ctx.replace_widget_theme::<ButtonStyle>(WidgetTheme);
    ctx.replace_widget_theme::<CheckboxStyle>(WidgetTheme);
    ctx.replace_widget_theme::<SeparatorStyle>(WidgetTheme);
}

pub(super) fn secondary_button<'a>(label: impl egui::IntoAtoms<'a>) -> egui::Button<'a> {
    egui::Button::new(label).with_class(SECONDARY_BUTTON)
}

pub(super) fn disclosure_button<'a>(content: impl egui::IntoAtoms<'a>) -> egui::Button<'a> {
    egui::Button::new(content)
        .frame(true)
        .with_class(DISCLOSURE_BUTTON)
}

pub(super) fn tab_bar<'a, T: PartialEq>(
    ui: &mut egui::Ui,
    selected: &mut T,
    tabs: impl IntoIterator<Item = (T, &'a str)>,
) {
    let width = ui.available_rect_before_wrap().x_range();
    let row = ui.horizontal_wrapped(|ui| {
        let mut indicator = None;
        for (tab, label) in tabs {
            let active = *selected == tab;
            let color = if active { TEXT } else { MUTED_TEXT };
            let response = ui.add(
                egui::Button::new(egui::RichText::new(label).color(color))
                    .selected(active)
                    .with_class(TAB_BUTTON),
            );
            if response.clicked() {
                *selected = tab;
                indicator = Some(response.rect);
            } else if active {
                indicator = Some(response.rect);
            }
        }
        indicator
    });

    let painter = ui.painter();
    painter.hline(
        width,
        row.response.rect.bottom(),
        Stroke::new(1.0, SEPARATOR),
    );
    if let Some(rect) = row.inner {
        painter.hline(rect.x_range(), rect.bottom(), Stroke::new(2.0, ACCENT));
    }
}

pub(super) fn checkbox_frame(border: Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(CONTROL)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(2)
}

pub(super) fn colored_checkbox_appearance(
    (foreground, background): (Color32, Color32),
    state: WidgetState,
    focus_color: Color32,
) -> (egui::Frame, Stroke) {
    let border = if state == WidgetState::Active {
        focus_color
    } else {
        Color32::BLACK
    };
    (
        checkbox_frame(border).fill(background),
        Stroke::new(CHECKMARK_STROKE.width, foreground),
    )
}

pub(super) fn flag_checkbox(
    ui: &mut egui::Ui,
    checked: &mut bool,
    attribute: PlayerAttribute,
) -> egui::Response {
    let (_, label) = player_attribute_description(attribute);
    // Allocate the checkbox in the parent layout so it can move the whole control to a new row.
    let checkbox = egui::Checkbox::new(checked, egui::RichText::new(label).color(Color32::WHITE));
    if let Some((_, class)) = PLAYER_FLAG_CLASSES
        .into_iter()
        .find(|(flag, _)| *flag == attribute)
    {
        ui.add(checkbox.with_class(class))
    } else {
        ui.add(checkbox)
    }
}

struct WidgetTheme;

impl StyleProvider<ButtonStyle> for WidgetTheme {
    fn style(&mut self, args: &StyleArgs<'_>) -> ButtonStyle {
        let mut style: ButtonStyle = DefaultStyle.style(args);
        if args.classes.has_class(&SECONDARY_BUTTON) {
            let frame = &mut style.atom_layout.frame;
            match args.state {
                WidgetState::Inactive | WidgetState::Noninteractive => {
                    frame.fill = Color32::TRANSPARENT;
                    frame.stroke.color = SEPARATOR;
                }
                WidgetState::Hovered | WidgetState::Active => frame.stroke.color = ACCENT,
            }
        } else if args.classes.has_class(&DISCLOSURE_BUTTON) {
            style.atom_layout.align2 = Some(egui::Align2::LEFT_CENTER);
            let frame = &mut style.atom_layout.frame;
            (frame.fill, frame.stroke.color) = match args.state {
                WidgetState::Inactive | WidgetState::Noninteractive => (CARD_FILL, BORDER),
                WidgetState::Hovered => (TABLE_ROW_LIGHT, SEPARATOR),
                WidgetState::Active => (TABLE_ROW_LIGHT, ACCENT),
            };
        } else if args.classes.has_class(&TAB_BUTTON) {
            let frame = &mut style.atom_layout.frame;
            frame.fill = match args.state {
                WidgetState::Hovered | WidgetState::Active => CARD_FILL,
                WidgetState::Inactive | WidgetState::Noninteractive => Color32::TRANSPARENT,
            };
            frame.stroke.color = if args.state == WidgetState::Active {
                ACCENT
            } else {
                Color32::TRANSPARENT
            };
        }
        style
    }
}

impl StyleProvider<CheckboxStyle> for WidgetTheme {
    fn style(&mut self, args: &StyleArgs<'_>) -> CheckboxStyle {
        let mut style: CheckboxStyle = DefaultStyle.style(args);
        let color = args.style.visuals.widgets.state(args.state).fg_stroke.color;
        if let Some((attribute, _)) = PLAYER_FLAG_CLASSES
            .into_iter()
            .find(|&(_, class)| args.classes.has_class(class))
        {
            style.checkbox_size = COLORED_CHECKBOX_SIZE;
            (style.checkbox_frame, style.check_stroke) =
                colored_checkbox_appearance(color_for_flag(attribute), args.state, color);
        } else {
            style.checkbox_size = CHECKBOX_SIZE;
            style.checkbox_frame = checkbox_frame(color);
            style.check_stroke = CHECKMARK_STROKE;
        }
        style.check_size = CHECKMARK_SIZE;
        style
    }
}

impl StyleProvider<SeparatorStyle> for WidgetTheme {
    fn style(&mut self, args: &StyleArgs<'_>) -> SeparatorStyle {
        let mut style: SeparatorStyle = DefaultStyle.style(args);
        style.stroke.color = SEPARATOR;
        style
    }
}

fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("Inter Semibold".into()))
}

pub(super) fn shortcut_font() -> FontId {
    FontId::new(11.0, FontFamily::Name("JetBrains Mono Medium".into()))
}

/// Shared floating window chrome, separate from the spacious content frame.
pub(super) fn window(ctx: &egui::Context, title: impl Into<String>) -> egui::Window<'static> {
    egui::Window::new(
        egui::RichText::new(title.into())
            .font(semibold(13.0))
            .color(TEXT),
    )
    .frame(modal_frame(ctx))
    .title_frame(
        egui::Frame::window(&ctx.global_style())
            .fill(TITLE_BAR)
            .inner_margin(egui::Margin::symmetric(10, 6)),
    )
    .collapsible(false)
}

pub(super) fn modal_frame(ctx: &egui::Context) -> egui::Frame {
    let style = ctx.global_style();
    egui::Frame::window(&style).inner_margin(style.spacing.window_margin)
}

pub(super) fn vertical_scroll_area_with_gutter(ui: &egui::Ui) -> egui::ScrollArea {
    let scroll_style = ui.spacing().scroll;
    let gutter =
        (scroll_style.bar_width + scroll_style.bar_inner_margin + scroll_style.bar_outer_margin)
            .ceil() as i8;
    egui::ScrollArea::vertical().content_margin(egui::Margin {
        right: gutter,
        ..scroll_style.content_margin
    })
}

pub(super) fn heading_font() -> FontId {
    semibold(17.0)
}

pub(super) fn section_heading(
    ui: &mut egui::Ui,
    text: impl Into<egui::RichText>,
) -> egui::Response {
    ui.add(egui::Label::new(text.into().heading().color(TEXT)).wrap())
}

pub(super) fn card_title(ui: &mut egui::Ui, text: impl Into<egui::RichText>) -> egui::Response {
    ui.add(egui::Label::new(text.into().font(semibold(15.0)).color(TEXT)).wrap())
}

pub(super) fn menu_bar() -> egui::MenuBar {
    egui::MenuBar::new()
        .style(|style: &mut egui::Style| {
            egui::containers::menu::menu_style(style);
            style.visuals.widgets.open.weak_bg_fill = HOVER;
            style.spacing.button_padding = egui::vec2(10.0, 4.0);
            style.spacing.interact_size.y = 26.0;
        })
        .config(
            egui::containers::menu::MenuConfig::new().style(|style: &mut egui::Style| {
                egui::containers::menu::menu_style(style);
                style.visuals.window_fill = MENU_FILL;
                style.visuals.widgets.open.weak_bg_fill = HOVER;
                style.spacing.button_padding = egui::vec2(10.0, 5.0);
                style.spacing.interact_size.y = 27.0;
                style.spacing.item_spacing.y = 3.0;
                style.visuals.weak_text_color = Some(Color32::WHITE);
            }),
        )
}

pub(super) fn menu_contents(ui: &mut egui::Ui) {
    ui.set_min_width(220.0);
}

/// Menu hints sit outside the menu instead of obscuring the following rows.
pub(super) trait MenuTooltip {
    fn menu_tooltip(self, text: impl Into<egui::WidgetText>) -> Self;
}

impl MenuTooltip for egui::Response {
    fn menu_tooltip(self, text: impl Into<egui::WidgetText>) -> Self {
        let menu = self
            .ctx
            .memory(|memory| memory.area_rect(self.layer_id.id))
            .unwrap_or(self.rect);
        let anchor = egui::Rect::from_min_max(
            egui::pos2(menu.left().min(self.rect.left()), self.rect.top()),
            egui::pos2(menu.right().max(self.rect.right()), self.rect.bottom()),
        );
        let frame = egui::Frame::popup(&self.ctx.global_style())
            .fill(TOOLTIP_BACKGROUND)
            .stroke(Stroke::new(1.0_f32, TOOLTIP_BORDER))
            .inner_margin(egui::Margin::symmetric(14, 10))
            .corner_radius(6);
        let mut tooltip = egui::Tooltip::for_enabled(&self);
        tooltip.popup = tooltip
            .popup
            .anchor(anchor)
            .align(egui::emath::RectAlign::RIGHT_START)
            .align_alternatives(&[
                egui::emath::RectAlign::LEFT_START,
                egui::emath::RectAlign::RIGHT_END,
                egui::emath::RectAlign::LEFT_END,
            ])
            .gap(12.0)
            .frame(frame)
            .width(280.0);
        tooltip.show(|ui| {
            ui.visuals_mut().override_text_color = Some(TOOLTIP_TEXT);
            ui.set_max_width(280.0);
            ui.add(egui::Label::new(text).wrap());
        });
        self
    }
}

pub fn muted_text() -> Color32 {
    MUTED_TEXT
}

/// egui 0.33 popups supply dismissal and navigation; add menu-bar hover switching.
pub fn menu_header<R>(
    ui: &mut egui::Ui,
    label: &str,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<Option<R>> {
    let group = ui.scope_id().with("open_menu_header");
    let previous = ui.ctx().data(|d| d.get_temp::<egui::Id>(group));
    let inactive = ui.visuals().widgets.inactive;
    if previous.is_some_and(|id| {
        id == ui.next_auto_id().with("popup") && egui::Popup::is_id_open(ui.ctx(), id)
    }) {
        ui.visuals_mut().widgets.inactive = ui.visuals().widgets.open;
    }
    let response = ui.button(label);
    ui.visuals_mut().widgets.inactive = inactive;
    let id = egui::Popup::default_response_id(&response);
    if response.enabled()
        && response.hovered()
        && previous.is_some_and(|p| p != id && egui::Popup::is_id_open(ui.ctx(), p))
    {
        egui::Popup::open_id(ui.ctx(), id);
    }
    let config = egui::containers::menu::MenuConfig::find(ui);
    let popup = egui::Popup::menu(&response)
        .width(220.0)
        .style(config.style.clone())
        .close_behavior(config.close_behavior)
        .info(
            egui::UiStackInfo::new(egui::UiKind::Menu)
                .with_tag_value(egui::containers::menu::MenuConfig::MENU_CONFIG_TAG, config),
        )
        .show(contents);
    if egui::Popup::is_id_open(ui.ctx(), id) {
        ui.ctx().data_mut(|d| d.insert_temp(group, id));
    }
    egui::InnerResponse::new(popup.map(|p| p.inner), response)
}

/// Common image surface, including the outline on top of loaded pixels.
pub fn image(ui: &mut egui::Ui, image: egui::Image<'_>) -> egui::Response {
    let response = ui.add(image.bg_fill(IMAGE_BACKGROUND));
    ui.painter().rect_stroke(
        response.rect,
        3.0,
        Stroke::new(1.0_f32, IMAGE_BORDER),
        egui::StrokeKind::Inside,
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_fonts_cover_braille_with_uniform_width_and_common_emoji() {
        let ctx = egui::Context::default();
        install(&ctx);
        ctx.run_pass(Default::default(), |ctx| {
            ctx.fonts_mut(|fonts| {
                for font in [FontId::proportional(13.0), heading_font(), shortcut_font()] {
                    let width = fonts.glyph_width(&font, '\u{2800}');
                    assert!(width > 0.0);
                    for codepoint in 0x2800..=0x28ff {
                        let glyph = char::from_u32(codepoint).unwrap();
                        assert!(fonts.has_glyph(&font, glyph), "Missing U+{codepoint:04X}");
                        assert!(
                            (fonts.glyph_width(&font, glyph) - width).abs() < 0.01,
                            "Uneven braille width at U+{codepoint:04X} in {font:?}"
                        );
                    }
                    assert!(fonts.has_glyphs(&font, "😀🔥👍💖⭐🕱"));
                    let galley = fonts.layout_no_wrap("⠀⠀⣠⣿⠿⠛\n⠀⣾⡿⠁ 😀🔥".into(), font, TEXT);
                    assert_eq!(galley.rows.len(), 2);
                }
            });
        })
        .drop_without_applying_deltas();
    }
}
