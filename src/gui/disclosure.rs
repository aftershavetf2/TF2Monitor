use super::theme;
use eframe::egui::{self, Ui, collapsing_header::CollapsingState};
use std::cell::Cell;

pub(super) fn show<R>(
    ui: &mut Ui,
    section: &'static str,
    title: impl Into<String>,
    open: &Cell<bool>,
    add_body: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let id = ui.make_persistent_id(section);
    // Share the open flag across profiles, but keep the measured height local to this view.
    let mut state = ui
        .ctx()
        .data(|data| data.get_temp::<CollapsingState>(id))
        .unwrap_or_else(|| CollapsingState::load_with_default_open(ui.ctx(), id, open.get()));
    state.set_open(open.get());

    let header = show_header(ui, &mut state, title.into());
    let body = state.show_body_indented(&header, ui, add_body);
    open.set(state.is_open());

    // CollapsingState stores its state as persistent when drawing the body. Keep it only in memory.
    state.remove(ui.ctx());
    ui.ctx().data_mut(|data| data.insert_temp(id, state));
    body.map(|body| body.inner)
}

fn show_header(ui: &mut Ui, state: &mut CollapsingState, title: String) -> egui::Response {
    let chevron = egui::IdSalt::new("disclosure_chevron");
    let button = theme::disclosure_button((
        egui::RichText::new(title).heading(),
        egui::Atom::grow(),
        egui::Atom::custom(chevron, egui::Vec2::splat(14.0)),
    ))
    .min_size(egui::vec2(
        ui.available_width(),
        ui.spacing().interact_size.y,
    ))
    .truncate()
    .atom_ui(ui);

    if button.response.clicked() {
        state.toggle(ui);
    }
    ui.ctx().accesskit_node_builder(button.response.id, |node| {
        node.set_role(egui::Role::DisclosureTriangle);
        node.set_expanded(state.is_open());
    });

    if let Some(rect) = button.rect(chevron) {
        let rotation =
            egui::emath::Rot2::from_angle(std::f32::consts::FRAC_PI_2 * state.openness(ui.ctx()));
        let points = [
            egui::vec2(-2.0, -4.0),
            egui::vec2(2.0, 0.0),
            egui::vec2(-2.0, 4.0),
        ]
        .map(|point| rect.center() + rotation * point);
        let color = ui.style().interact(&button.response).fg_stroke.color;
        ui.painter().add(egui::Shape::line(
            points.to_vec(),
            egui::Stroke::new(1.5, color),
        ));
    }
    button.response
}
