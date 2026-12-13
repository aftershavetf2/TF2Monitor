//! Spring layout of the friendships currently present on the server.
use super::{colors, markings, theme};
use crate::{
    models::{AppWin, steamid::SteamID},
    tf2::lobby::{Lobby, Player, Team},
    tf2bd::player_lists::PlayerLists,
};
use eframe::egui::{
    self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, vec2,
};

const CARD_SIZE: Vec2 = vec2(280.0, 54.0);
// Bound the extra work in exceptionally dense friendship graphs. The cursor
// rotates through candidates so every connection is still considered over time.
const AVOIDANCE_BUDGET: usize = 8192;
const NODE_REPULSION_RANGE: f32 = 160.0;
const NODE_REPULSION_STRENGTH: f32 = 600.0;
const CENTER_PULL: f32 = 0.12;
const SETTLING_LIMIT: f32 = 2.0;
const SETTLED_SPEED: f32 = 3.0;
const SETTLED_FRAMES: u8 = 8;
const MIN_MOVEMENT_SPEED: f32 = 0.3;

struct Node {
    steamid: SteamID,
    position: Pos2,
    velocity: Vec2,
}

#[derive(Default)]
struct Settling {
    elapsed: f32,
    quiet_frames: u8,
}

pub struct OverviewState {
    include_flagged_players: bool,
    card_size: Vec2,
    nodes: Vec<Node>,
    edges: Vec<(usize, usize)>,
    view: Rect,
    lobby_id: String,
    avoidance_cursor: usize,
    settling: Option<Settling>,
}

impl Default for OverviewState {
    fn default() -> Self {
        Self {
            include_flagged_players: true,
            card_size: CARD_SIZE,
            nodes: Vec::new(),
            edges: Vec::new(),
            view: Rect::NOTHING,
            lobby_id: String::new(),
            avoidance_cursor: 0,
            settling: None,
        }
    }
}

/// Sort by identity so incoming lobby updates do not shuffle the simulation.
fn graph<'a>(
    lobby: &'a Lobby,
    include_flagged_players: bool,
    lists: &PlayerLists,
) -> (Vec<&'a Player>, Vec<(usize, usize)>) {
    let mut players: Vec<_> = lobby.players.iter().collect();
    players.sort_by_key(|player| player.steamid.to_u64());
    players.retain(|player| {
        players_have_friend(lobby, player)
            || (include_flagged_players
                && (is_flagged_or_banned(player) || lists.has_match(player.steamid)))
    });
    let mut edges = Vec::new();
    for (a, player) in players.iter().enumerate() {
        for (b, other) in players.iter().enumerate().skip(a + 1) {
            if lobby.friendships.are_friends(player.steamid, other.steamid) {
                edges.push((a, b));
            }
        }
    }
    (players, edges)
}

fn is_flagged_or_banned(player: &Player) -> bool {
    player
        .steam_bans
        .as_ref()
        .is_some_and(|b| b.vac_banned || b.number_of_game_bans > 0 || b.community_banned)
        || player
            .reputation
            .as_ref()
            .is_some_and(|r| !r.source_bans.is_empty())
        || player.player_info.as_ref().is_some_and(|p| {
            p.attributes
                .iter()
                .any(|flag| *flag != crate::tf2bd::models::PlayerAttribute::Cool)
        })
}

fn players_have_friend(lobby: &Lobby, player: &Player) -> bool {
    lobby.players.iter().any(|other| {
        other.steamid != player.steamid
            && lobby.friendships.are_friends(player.steamid, other.steamid)
    })
}

impl OverviewState {
    fn sync_layout(
        &mut self,
        players: &[&Player],
        edges: Vec<(usize, usize)>,
        lobby_id: &str,
        card_width: f32,
        fit_requested: bool,
    ) {
        let size_changed = self.card_size.x != card_width;
        self.card_size.x = card_width;
        self.sync(players, edges, lobby_id);
        if size_changed {
            self.restart_layout();
        }
        if (fit_requested || size_changed) && !players.is_empty() {
            self.fit();
        }
    }

    fn sync(&mut self, players: &[&Player], edges: Vec<(usize, usize)>, lobby_id: &str) {
        if self.lobby_id != lobby_id {
            *self = Self {
                lobby_id: lobby_id.to_owned(),
                include_flagged_players: self.include_flagged_players,
                card_size: self.card_size,
                ..Default::default()
            };
        }
        let changed = self.nodes.len() != players.len()
            || self
                .nodes
                .iter()
                .zip(players)
                .any(|(node, player)| node.steamid != player.steamid)
            || self.edges != edges;
        if !changed {
            return;
        }

        let radius = (players.len() as f32 * 40.0).max(180.0);
        self.nodes = players
            .iter()
            .enumerate()
            .map(|(index, player)| {
                if let Some(node) = self
                    .nodes
                    .iter()
                    .find(|node| node.steamid == player.steamid)
                {
                    return Node {
                        steamid: node.steamid,
                        position: node.position,
                        velocity: Vec2::ZERO,
                    };
                }
                let angle = index as f32 * std::f32::consts::TAU / players.len().max(1) as f32;
                Node {
                    steamid: player.steamid,
                    position: Pos2::ZERO + vec2(angle.cos(), angle.sin()) * radius,
                    velocity: Vec2::ZERO,
                }
            })
            .collect();
        self.edges = edges;
        self.avoidance_cursor = 0;
        // Settle the initial arrangement before fitting the camera.
        for _ in 0..180 {
            self.step(1.0 / 60.0, None);
        }
        self.fit();
        self.restart_layout();
    }

    fn fit(&mut self) {
        self.view = self
            .nodes
            .iter()
            .fold(Rect::NOTHING, |bounds, node| {
                bounds.union(Rect::from_center_size(node.position, self.card_size))
            })
            .expand(60.0);
    }

    fn restart_layout(&mut self) {
        self.settling = Some(Settling::default());
    }

    fn advance_layout(&mut self, dt: f32, dragged: Option<usize>) -> bool {
        if dragged.is_some() {
            self.restart_layout();
        }
        let Some(mut settling) = self.settling.take() else {
            return false;
        };
        let speed = self.step(dt, dragged);
        if dragged.is_none() {
            settling.elapsed += dt;
            if speed <= SETTLED_SPEED {
                settling.quiet_frames += 1;
            } else {
                settling.quiet_frames = 0;
            }
        }
        if settling.elapsed >= SETTLING_LIMIT || settling.quiet_frames >= SETTLED_FRAMES {
            for node in &mut self.nodes {
                node.velocity = Vec2::ZERO;
            }
        } else {
            self.settling = Some(settling);
        }
        // The scene was drawn before this step, so paint its final positions too.
        self.settling.is_some() || speed > MIN_MOVEMENT_SPEED
    }

    fn step(&mut self, dt: f32, dragged: Option<usize>) -> f32 {
        let mut forces = vec![Vec2::ZERO; self.nodes.len()];
        for a in 0..self.nodes.len() {
            for b in a + 1..self.nodes.len() {
                let delta = self.nodes[b].position - self.nodes[a].position;
                let force = card_repulsion(delta, self.card_size);
                forces[a] -= force;
                forces[b] += force;
            }
        }
        for &(a, b) in &self.edges {
            let delta = self.nodes[b].position - self.nodes[a].position;
            let force = delta.normalized() * (delta.length() - (self.card_size.x + 51.0)) * 3.0;
            forces[a] += force;
            forces[b] -= force;
        }
        let mut avoidance = vec![Vec2::ZERO; self.nodes.len()];
        self.add_avoidance_forces(&mut avoidance);
        for (force, penalty) in forces.iter_mut().zip(avoidance) {
            // Keep collision separation stronger than accumulated crossing
            // penalties in dense/non-planar groups where crossings are inevitable.
            *force += penalty * (600.0 / penalty.length().max(600.0));
        }
        self.avoidance_cursor = self.avoidance_cursor.wrapping_add(AVOIDANCE_BUDGET);
        let damping = (-6.0 * dt).exp();
        let mut max_speed: f32 = 0.0;
        for (index, node) in self.nodes.iter_mut().enumerate() {
            if dragged == Some(index) {
                node.velocity = Vec2::ZERO;
                continue;
            }
            // Pull toward the graph origin independently of the camera.
            forces[index] -= node.position.to_vec2() * CENTER_PULL;
            node.velocity = (node.velocity + forces[index] * dt) * damping;
            let speed = node.velocity.length();
            if speed > 350.0 {
                node.velocity *= 350.0 / speed;
            }
            let speed = speed.min(350.0);
            if speed > MIN_MOVEMENT_SPEED {
                node.position += node.velocity * dt;
            }
            max_speed = max_speed.max(speed);
        }
        max_speed
    }

    fn add_avoidance_forces(&self, forces: &mut [Vec2]) {
        self.add_card_obstruction_forces(forces);
        self.add_edge_crossing_forces(forces);
    }

    fn add_card_obstruction_forces(&self, forces: &mut [Vec2]) {
        let node_count = self.nodes.len();
        let card_checks = self.edges.len() * node_count;
        for offset in 0..card_checks.min(AVOIDANCE_BUDGET) {
            let candidate = (self.avoidance_cursor.wrapping_add(offset)) % card_checks;
            let (a, b) = self.edges[candidate / node_count];
            let obstacle = candidate % node_count;
            if obstacle == a || obstacle == b {
                continue;
            }
            let start = self.nodes[a].position;
            let delta = self.nodes[b].position - start;
            if delta.length_sq() < 1.0 {
                continue;
            }
            let center = self.nodes[obstacle].position;
            let bounds = Rect::from_center_size(center, self.card_size).expand(14.0);
            let Some((entry, exit)) = segment_rect_interval(start, start + delta, bounds) else {
                continue;
            };
            let t = ((center - start).dot(delta) / delta.length_sq()).clamp(entry, exit);
            let closest = start + delta * t;
            let normal = vec2(-delta.y, delta.x).normalized();
            let distance = (center - closest).dot(normal);
            // Projection of the rectangular card onto the line's normal.
            let clearance = normal.abs().dot(self.card_size * 0.5) + 16.0;
            let side = if distance < 0.0 { -1.0 } else { 1.0 };
            let force = normal * side * ((clearance - distance.abs()) * 16.0).clamp(0.0, 1800.0);
            forces[obstacle] += force;
            forces[a] -= force * (1.0 - t);
            forces[b] -= force * t;
        }
    }

    fn add_edge_crossing_forces(&self, forces: &mut [Vec2]) {
        let edge_count = self.edges.len();
        let pair_checks = edge_count * edge_count;
        for offset in 0..pair_checks.min(AVOIDANCE_BUDGET) {
            let candidate = (self.avoidance_cursor.wrapping_add(offset)) % pair_checks;
            let first = candidate / edge_count;
            let second = candidate % edge_count;
            if first >= second {
                continue;
            }
            let (a, b) = self.edges[first];
            let (c, d) = self.edges[second];
            if a == c || a == d || b == c || b == d {
                continue;
            }
            let [pa, pb, pc, pd] = [a, b, c, d].map(|index| self.nodes[index].position);
            if !Rect::from_two_pos(pa, pb).intersects(Rect::from_two_pos(pc, pd)) {
                continue;
            }
            let Some((t, u)) = crossing(pa, pb, pc, pd) else {
                continue;
            };
            let ab_normal = vec2(-(pb - pa).y, (pb - pa).x).normalized();
            let cd_normal = vec2(-(pd - pc).y, (pd - pc).x).normalized();
            // Move the endpoint closest to the other line across it. Moving
            // whole edges apart can leave a symmetric X locked in place.
            let candidates = [
                (a, b, c, d, u, cd_normal),
                (b, a, c, d, u, cd_normal),
                (c, d, a, b, t, ab_normal),
                (d, c, a, b, t, ab_normal),
            ];
            let &(node, partner, other_a, other_b, along, normal) = candidates
                .iter()
                .min_by(|left, right| {
                    let distance = |entry: &(usize, usize, usize, usize, f32, Vec2)| {
                        ((self.nodes[entry.0].position - self.nodes[entry.2].position).dot(entry.5))
                            .abs()
                    };
                    distance(left).total_cmp(&distance(right))
                })
                .unwrap();
            let origin = self.nodes[other_a].position;
            let distance = (self.nodes[node].position - origin).dot(normal).abs();
            let side = if (self.nodes[partner].position - origin).dot(normal) < 0.0 {
                -1.0
            } else {
                1.0
            };
            let force = normal * side * ((distance + 60.0) * 40.0).min(6000.0);
            forces[node] += force;
            forces[other_a] -= force * (1.0 - along);
            forces[other_b] -= force * along;
        }
    }
}

fn card_repulsion(delta: Vec2, card_size: Vec2) -> Vec2 {
    let gap = (delta.abs() - card_size).max(Vec2::ZERO);
    let gap_distance = gap.length();
    if gap_distance >= NODE_REPULSION_RANGE {
        return Vec2::ZERO;
    }
    let distance = delta.length().max(1.0);
    let direction = if delta.length_sq() < 0.01 {
        vec2(1.0, 0.5).normalized()
    } else {
        delta / distance
    };
    let outward = if gap_distance > 0.1 {
        vec2(gap.x * delta.x.signum(), gap.y * delta.y.signum()).normalized()
    } else {
        direction
    };
    let strength = (1.0 - gap_distance / NODE_REPULSION_RANGE).powi(2);
    let mut force = (direction * (1_500_000.0 / distance.powi(2)).min(1800.0)
        + outward * NODE_REPULSION_STRENGTH)
        * strength;
    // Keep the rectangular player cards apart, even in dense groups.
    let overlap = card_size + Vec2::splat(22.0) - delta.abs();
    if overlap.x > 0.0 && overlap.y > 0.0 {
        force += if overlap.x < overlap.y {
            vec2(if delta.x >= 0.0 { 1.0 } else { -1.0 }, 0.0) * overlap.x * 80.0
        } else {
            vec2(0.0, if delta.y >= 0.0 { 1.0 } else { -1.0 }) * overlap.y * 80.0
        };
    }
    force
}

fn segment_rect_interval(start: Pos2, end: Pos2, rect: Rect) -> Option<(f32, f32)> {
    let delta = end - start;
    let mut entry = 0.0_f32;
    let mut exit = 1.0_f32;
    for (origin, direction, min, max) in [
        (start.x, delta.x, rect.min.x, rect.max.x),
        (start.y, delta.y, rect.min.y, rect.max.y),
    ] {
        if direction.abs() < 0.0001 {
            if origin < min || origin > max {
                return None;
            }
        } else {
            let a = (min - origin) / direction;
            let b = (max - origin) / direction;
            entry = entry.max(a.min(b));
            exit = exit.min(a.max(b));
            if entry > exit {
                return None;
            }
        }
    }
    Some((entry, exit))
}

/// Interior intersection of two segments; touching/shared endpoints are allowed.
fn crossing(a: Pos2, b: Pos2, c: Pos2, d: Pos2) -> Option<(f32, f32)> {
    let cross = |u: Vec2, v: Vec2| u.x * v.y - u.y * v.x;
    let ab = b - a;
    let cd = d - c;
    let denominator = cross(ab, cd);
    if denominator.abs() < 0.001 {
        return None;
    }
    let t = cross(c - a, cd) / denominator;
    let u = cross(c - a, ab) / denominator;
    (t > 0.0 && t < 1.0 && u > 0.0 && u < 1.0).then_some((t, u))
}

pub fn show(app_win: &mut AppWin, ui: &mut Ui) {
    let (_, fit_requested) = egui::containers::Sides::new().shrink_left().wrap().show(
        ui,
        |ui| {
            ui.checkbox(
                &mut app_win.overview.include_flagged_players,
                "Include flagged or banned players",
            )
            .on_hover_text("Also show players without friend connections who have negative flags, Steam bans, SourceBans history, or TF2BD list matches.");
        },
        |ui| ui.add(theme::secondary_button("Fit to View")).clicked(),
    );
    let lists = &app_win.tf2bd_lists;
    let (players, edges) = graph(
        &app_win.lobby,
        app_win.overview.include_flagged_players,
        lists,
    );
    let card_width = players
        .iter()
        .map(|player| required_card_width(ui, player, lists))
        .fold(CARD_SIZE.x, f32::max);
    let state = &mut app_win.overview;
    state.sync_layout(
        &players,
        edges,
        &app_win.lobby.lobby_id,
        card_width,
        fit_requested,
    );
    // The scene is a sublayer above this UI, so its nodes cover the help text.
    paint_canvas_help(ui, ui.available_rect_before_wrap());
    if players.is_empty() {
        ui.centered_and_justified(|ui| {
            ui.weak(if state.include_flagged_players {
                "No friendships or flagged or banned players found on this server yet."
            } else {
                "No friendships found among players on this server yet."
            });
        });
        return;
    }

    let interaction = show_scene(ui, state, &players, lists, app_win.selected_player);
    let dt = ui
        .input(|input| input.stable_dt)
        .clamp(1.0 / 240.0, 1.0 / 30.0);
    if state.advance_layout(dt, interaction.dragged) {
        ui.ctx().request_repaint();
    }
    if let Some(steamid) = interaction.selected {
        app_win.set_selected_player(steamid);
    }
    if let Some(steamid) = interaction.open_details {
        app_win.open_player_details_window(steamid);
    }
}

#[derive(Default)]
struct SceneInteraction {
    selected: Option<SteamID>,
    open_details: Option<SteamID>,
    dragged: Option<usize>,
}

fn show_scene(
    ui: &mut Ui,
    state: &mut OverviewState,
    players: &[&Player],
    lists: &PlayerLists,
    selected_player: Option<SteamID>,
) -> SceneInteraction {
    let mut interaction = SceneInteraction::default();
    let mut view = state.view;
    egui::Scene::new()
        .scroll_zooms(true)
        .zoom_range(0.05..=2.0)
        .show(ui, &mut view, |ui| {
            paint_connections(ui, state, players);
            for (index, player) in players.iter().enumerate() {
                let node = &mut state.nodes[index];
                let rect = Rect::from_center_size(node.position, state.card_size);
                ui.expand_to_include_rect(rect.expand(30.0));
                let response = ui.interact(
                    rect,
                    ui.scope_id().with(player.steamid.to_u64()),
                    Sense::click_and_drag(),
                );
                if response.dragged() {
                    node.position += response.drag_delta();
                    interaction.dragged = Some(index);
                }
                if response.clicked() {
                    interaction.selected = Some(player.steamid);
                }
                if response.double_clicked() {
                    interaction.open_details = Some(player.steamid);
                }
                response
                    .clone()
                    .on_hover_text(format!("{}\nClick for details · drag to move", player.name));
                paint_player_card(
                    ui,
                    player,
                    rect,
                    lists,
                    selected_player == Some(player.steamid) || response.hovered(),
                );
            }
        });
    state.view = view;
    interaction
}

fn paint_connections(ui: &Ui, state: &OverviewState, players: &[&Player]) {
    let painter = ui.painter();
    let edge_stroke = Stroke::new(1.5_f32, theme::TEXT.gamma_multiply(0.65));
    let pointer = connection_hover_pointer(ui, state);
    let mut hovered: Option<(f32, SteamID, SteamID, i64)> = None;
    for &(a, b) in &state.edges {
        let start = card_edge(
            state.nodes[a].position,
            state.nodes[b].position,
            state.card_size,
        );
        let end = card_edge(
            state.nodes[b].position,
            state.nodes[a].position,
            state.card_size,
        );
        let delta = end - start;
        if delta.dot(state.nodes[b].position - state.nodes[a].position) <= 0.0 {
            continue;
        }
        let a = players[a];
        let b = players[b];
        if let Some(at) = a
            .former_friends
            .get(&b.steamid)
            .or_else(|| b.former_friends.get(&a.steamid))
        {
            paint_former_friendship(painter, start, end, edge_stroke);
            if let Some((pos, radius)) = pointer
                && let distance = distance_to_connection(pos, start, end)
                && distance <= radius
                && hovered.is_none_or(|(best, ..)| distance < best)
            {
                hovered = Some((distance, a.steamid, b.steamid, *at));
            }
        } else {
            // Steam friendship is mutual: show arrowheads at both ends.
            painter.line_segment([start, end], edge_stroke);
            arrowhead(painter, start, -delta.normalized(), edge_stroke);
            arrowhead(painter, end, delta.normalized(), edge_stroke);
        }
    }
    if let Some((_, first, second, observed_at)) = hovered {
        egui::Tooltip::always_open(
            ui.ctx().clone(),
            ui.layer_id(),
            ui.scope_id().with((first, second)),
            egui::PopupAnchor::Pointer,
        )
        .gap(12.0)
        .show(|ui| ui.label(super::friend_list::removed_tooltip(observed_at)));
    }
}

fn connection_hover_pointer(ui: &Ui, state: &OverviewState) -> Option<(Pos2, f32)> {
    if !ui.rect_contains_pointer(ui.clip_rect()) || ui.input(|input| input.pointer.any_down()) {
        return None;
    }
    let from_global = ui
        .ctx()
        .layer_transform_from_global(ui.layer_id())
        .unwrap_or_default();
    let pos = from_global * ui.ctx().pointer_hover_pos()?;
    let over_card = state
        .nodes
        .iter()
        .any(|node| Rect::from_center_size(node.position, state.card_size).contains(pos));
    (!over_card).then_some((pos, 6.0 * from_global.scaling))
}

fn paint_former_friendship(painter: &egui::Painter, start: Pos2, end: Pos2, stroke: Stroke) {
    if !painter
        .clip_rect()
        .expand(stroke.width)
        .intersects(Rect::from_two_pos(start, end))
    {
        return;
    }
    let delta = end - start;
    let length = delta.length();
    let dash_length = (length / 3.0).min(9.0).max(length / 256.0);
    painter.extend(egui::Shape::dashed_line(
        &[start, end],
        stroke,
        dash_length,
        dash_length * 0.65,
    ));
}

fn distance_to_connection(pos: Pos2, start: Pos2, end: Pos2) -> f32 {
    let delta = end - start;
    let along = ((pos - start).dot(delta) / delta.length_sq()).clamp(0.0, 1.0);
    pos.distance(start + delta * along)
}

fn paint_player_card(
    ui: &mut Ui,
    player: &Player,
    rect: Rect,
    lists: &PlayerLists,
    highlighted: bool,
) {
    let painter = ui.painter();
    let border = match player.team {
        Team::Blue => colors::TEAM_BLU_COLOR,
        Team::Red => colors::TEAM_RED_COLOR,
        Team::Spec => Color32::LIGHT_GRAY,
        Team::Unknown => colors::GRAY,
    };
    painter.rect(
        rect,
        6.0,
        theme::CONTROL,
        Stroke::new(2.5_f32, border),
        StrokeKind::Inside,
    );
    if highlighted {
        painter.rect_stroke(
            rect.expand(3.0),
            8.0,
            Stroke::new(1.0_f32, theme::TEXT),
            StrokeKind::Outside,
        );
    }
    let avatar = Rect::from_min_size(rect.min + vec2(8.0, 9.0), Vec2::splat(36.0));
    if let Some(info) = &player.steam_info {
        egui::Image::new(&info.avatar_thumb)
            .corner_radius(3.0)
            .paint_at(ui, avatar);
    } else {
        painter.rect_filled(avatar, 3.0, theme::PANEL);
        painter.text(
            avatar.center(),
            Align2::CENTER_CENTER,
            "?",
            FontId::proportional(18.0),
            theme::TEXT,
        );
    }
    paint_player_label(ui, player, rect, lists);
}

fn paint_canvas_help(ui: &Ui, canvas: Rect) {
    let mut job = egui::text::LayoutJob::simple(
        "Drag players to rearrange\nDrag background to pan\nScroll to zoom".into(),
        FontId::proportional(11.0),
        theme::muted_text(),
        (canvas.width() - 24.0).max(1.0),
    );
    job.halign = egui::Align::RIGHT;
    let painter = ui
        .painter()
        .with_clip_rect(canvas.intersect(ui.clip_rect()));
    let text = painter.layout_job(job);
    painter.galley(
        canvas.max - Vec2::splat(12.0) - text.size(),
        text,
        theme::muted_text(),
    );
}

fn required_card_width(ui: &mut Ui, player: &Player, lists: &PlayerLists) -> f32 {
    // Keep enough room for a readable name even when every badge is present.
    (53.0 + 96.0 + ui.spacing().item_spacing.x + player_badge_width(ui, player, lists) + 8.0)
        .max(CARD_SIZE.x)
}

fn player_badge_width(ui: &mut Ui, player: &Player, lists: &PlayerLists) -> f32 {
    let mut measure = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("overview_badges_measure", player.steamid.to_u64()))
            .max_rect(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, CARD_SIZE.y)))
            .layout(egui::Layout::left_to_right(egui::Align::Center))
            .sizing_pass()
            .invisible(),
    );
    markings::add_reputation(&mut measure, player, lists);
    measure.min_size().x
}

fn paint_player_label(ui: &mut Ui, player: &Player, card: Rect, lists: &PlayerLists) {
    let content = Rect::from_min_max(
        egui::pos2(card.left() + 53.0, card.top()),
        egui::pos2(card.right() - 8.0, card.bottom()),
    );
    let badge_width = player_badge_width(ui, player, lists);
    let gap = if badge_width > 0.0 {
        ui.spacing().item_spacing.x
    } else {
        0.0
    };
    let mut text = egui::text::LayoutJob::simple_singleline(
        player.name.clone(),
        FontId::proportional(13.0),
        theme::TEXT,
    );
    text.wrap.max_width = (content.width() - badge_width - gap).max(1.0);
    text.wrap.max_rows = 1;
    text.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(text);
    let badge_left = content.left() + galley.size().x + gap;
    ui.painter().galley(
        egui::pos2(content.left(), card.center().y - galley.size().y / 2.0),
        galley,
        theme::TEXT,
    );
    let mut badges = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("overview_badges", player.steamid.to_u64()))
            .max_rect(Rect::from_min_max(
                egui::pos2(badge_left, content.top()),
                content.max,
            ))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    markings::add_reputation(&mut badges, player, lists);
}

fn card_edge(center: Pos2, toward: Pos2, card_size: Vec2) -> Pos2 {
    let direction = toward - center;
    let half = card_size * 0.5 + Vec2::splat(5.0);
    let scale = (half.x / direction.x.abs().max(0.001)).min(half.y / direction.y.abs().max(0.001));
    center + direction * scale
}

fn arrowhead(painter: &egui::Painter, tip: Pos2, direction: Vec2, stroke: Stroke) {
    let side = vec2(-direction.y, direction.x) * 4.0;
    let base = tip - direction * 8.0;
    painter.line_segment([base + side, tip], stroke);
    painter.line_segment([base - side, tip], stroke);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tf2::lobby::friendships::Friendships;

    fn lobby() -> Lobby {
        let mut lobby = Lobby::default();
        lobby.players = (1..=5)
            .map(|id| Player {
                steamid: SteamID::from_u64(id),
                name: format!("Player {id}"),
                friends: (id == 1).then(|| [SteamID::from_u64(2), SteamID::from_u64(99)].into()),
                ..Default::default()
            })
            .collect();
        lobby.friendships = Friendships::from_lobby(&lobby);
        lobby
    }

    #[test]
    fn only_current_players_with_friends_are_shown_once_including_private_profiles() {
        let mut lobby = lobby();
        let (players, edges) = graph(&lobby, false, &PlayerLists::default());
        assert_eq!(
            players
                .iter()
                .map(|p| p.steamid.to_u64())
                .collect::<Vec<_>>(),
            [1, 2]
        );
        assert_eq!(edges, [(0, 1)]);
        assert!(players[1].friends.is_none());
        lobby.players.remove(1);
        // Even if the friendship cache hasn't refreshed, departed players disappear.
        assert!(graph(&lobby, false, &PlayerLists::default()).0.is_empty());
    }

    fn bans(vac: bool, game: bool) -> crate::tf2::steamapi::SteamPlayerBan {
        crate::tf2::steamapi::SteamPlayerBan {
            steamid: SteamID::from_u64(3),
            community_banned: false,
            vac_banned: vac,
            number_of_vac_bans: u32::from(vac),
            days_since_last_ban: 10,
            number_of_game_bans: u32::from(game),
        }
    }

    fn reputation(warning: bool) -> crate::reputation::Reputation {
        let mut record = crate::ban_data::tests::ban();
        record.reason = Some(if warning { "Cheating" } else { "Spam" }.into());
        crate::reputation::Reputation {
            steamid: SteamID::from_u64(5),
            complete: true,
            source_bans: vec![crate::reputation::SourceBan {
                source: "Test".into(),
                record,
            }],
        }
    }

    #[test]
    fn optional_filter_adds_isolated_flagged_and_banned_players_without_false_friendships() {
        use crate::tf2bd::models::{PlayerAttribute, PlayerInfo};
        let mut lobby = lobby();
        lobby.players[2].steam_bans = Some(bans(true, false));
        lobby.players[3].steam_bans = Some(bans(false, true));
        lobby.players[4].reputation = Some(reputation(false));
        for (id, flag) in [(6, PlayerAttribute::Cool), (7, PlayerAttribute::Cheater)] {
            lobby.players.push(Player {
                steamid: SteamID::from_u64(id),
                player_info: Some(PlayerInfo {
                    attributes: vec![flag],
                    ..Default::default()
                }),
                ..Default::default()
            });
        }
        assert_eq!(graph(&lobby, false, &PlayerLists::default()).0.len(), 2);
        let (players, edges) = graph(&lobby, true, &PlayerLists::default());
        assert_eq!(
            players
                .iter()
                .map(|p| p.steamid.to_u64())
                .collect::<Vec<_>>(),
            [1, 2, 3, 4, 5, 7]
        );
        assert_eq!(edges, [(0, 1)]);
        let mut state = OverviewState {
            include_flagged_players: true,
            ..Default::default()
        };
        state.sync(&players, edges, "new session");
        assert!(state.include_flagged_players);
    }

    #[test]
    fn shared_ban_badges_follow_name_only_when_present_and_fit_inside_card() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        for flags in 0..8 {
            for warning in [false, true] {
                let player = Player {
                    steamid: SteamID::from_u64(1),
                    name: "A very long player name that needs to truncate".into(),
                    steam_bans: Some(bans(flags & 1 != 0, flags & 2 != 0)),
                    reputation: (flags & 4 != 0).then(|| reputation(warning)),
                    ..Default::default()
                };
                let card = Rect::from_min_size(egui::pos2(20.0, 20.0), CARD_SIZE);
                let output = super::super::tests::run_ui(
                    &ctx,
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(500.0, 200.0))),
                        ..Default::default()
                    },
                    |root| {
                        egui::CentralPanel::default().show(root, |ui| {
                            paint_player_label(ui, &player, card, &PlayerLists::default())
                        });
                    },
                );
                let texts: Vec<_> = output
                    .shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        egui::Shape::Text(t) => Some(t),
                        _ => None,
                    })
                    .collect();
                let badges: Vec<_> = texts
                    .iter()
                    .filter(|t| ["VAC", "GB", "SB", "SB Cheat"].contains(&t.galley.text()))
                    .collect();
                assert_eq!(
                    badges.iter().map(|t| t.galley.text()).collect::<Vec<_>>(),
                    [
                        (flags & 1 != 0, "VAC"),
                        (flags & 2 != 0, "GB"),
                        (flags & 4 != 0, if warning { "SB Cheat" } else { "SB" })
                    ]
                    .into_iter()
                    .filter_map(|(show, label)| show.then_some(label))
                    .collect::<Vec<_>>()
                );
                let name = texts[0];
                if flags == 0 {
                    assert!(name.galley.size().x > 150.0);
                }
                let mut right = name.pos.x + name.galley.size().x;
                for badge in badges {
                    assert!(badge.pos.x > right, "Name and badges must not overlap");
                    right = badge.pos.x + badge.galley.size().x;
                    assert!(
                        right <= card.right() - 8.0,
                        "Badges must fit inside the card"
                    );
                }
            }
        }
    }

    #[test]
    fn all_markings_share_grid_badges_and_leave_room_for_name() {
        use crate::tf2bd::models::{PlayerAttribute::*, PlayerInfo};
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let player = Player {
            steamid: SteamID::from_u64(1),
            name: "A long player name with every marking".into(),
            steam_bans: Some(bans(true, true)),
            reputation: Some(reputation(true)),
            player_info: Some(PlayerInfo {
                attributes: vec![Cool, Cheater, Bot, Suspicious, Toxic, Exploiter],
                ..Default::default()
            }),
            ..Default::default()
        };
        let mut card = Rect::NOTHING;
        let output = super::super::tests::run_ui(
            &ctx,
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 200.0))),
                ..Default::default()
            },
            |root| {
                egui::CentralPanel::default().show(root, |ui| {
                    let width = required_card_width(ui, &player, &PlayerLists::default());
                    card = Rect::from_min_size(egui::pos2(20.0, 20.0), vec2(width, CARD_SIZE.y));
                    paint_player_label(ui, &player, card, &PlayerLists::default());
                });
            },
        );
        assert!(card.width() > CARD_SIZE.x);
        let texts: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t),
                _ => None,
            })
            .collect();
        assert_eq!(
            texts
                .iter()
                .skip(1)
                .map(|t| t.galley.text())
                .collect::<Vec<_>>(),
            ["VAC", "GB", "★", "C", "B", "S", "T", "E", "SB Cheat"]
        );
        assert!(texts[0].galley.size().x >= 80.0);
        for pair in texts.windows(2) {
            assert!(pair[0].pos.x + pair[0].galley.size().x < pair[1].pos.x);
        }
        assert!(
            texts.last().unwrap().pos.x + texts.last().unwrap().galley.size().x
                < card.right() - 8.0
        );
    }

    #[test]
    fn canvas_help_stays_in_bottom_right_and_is_painted_below_nodes() {
        let mut app = crate::models::player_profile::test_app();
        app.lobby = lobby();
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut previous_corner = None;
        for frame in 0..2 {
            if frame == 1 {
                app.overview.view = app.overview.view.translate(vec2(90.0, -70.0));
            }
            let mut expected = Pos2::ZERO;
            let output = super::super::tests::run_ui(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0))),
                    ..Default::default()
                },
                |root| {
                    egui::CentralPanel::default().show(root, |ui| {
                        expected = ui.max_rect().max - Vec2::splat(12.0);
                        show(&mut app, ui);
                    });
                },
            );
            let (help_index, help) = output
                .shapes
                .iter()
                .enumerate()
                .find_map(|(index, s)| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text().contains("Scroll to zoom") => {
                        Some((index, t))
                    }
                    _ => None,
                })
                .unwrap();
            let corner = help.pos + help.galley.size();
            assert!(corner.distance(expected) < 0.1);
            if let Some(previous) = previous_corner {
                assert!(corner.distance(previous) < 0.1);
            }
            previous_corner = Some(corner);
            let node_index = output
                .shapes
                .iter()
                .position(
                    |s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == "Player 1"),
                )
                .unwrap();
            assert!(
                help_index < node_index,
                "Scene nodes must be painted over the fixed help text"
            );
        }
    }

    #[test]
    fn spring_layout_stays_finite_separates_cards_and_preserves_positions_on_refresh() {
        let lobby = lobby();
        let (players, edges) = graph(&lobby, false, &PlayerLists::default());
        let mut state = OverviewState::default();
        state.sync(&players, edges.clone(), "server");
        for _ in 0..1200 {
            state.step(1.0 / 60.0, None);
        }
        assert!(state.nodes.iter().all(|node| node.position.is_finite()));
        let a = Rect::from_center_size(state.nodes[0].position, CARD_SIZE);
        let b = Rect::from_center_size(state.nodes[1].position, CARD_SIZE);
        assert!(!a.intersects(b));
        let positions: Vec<_> = state.nodes.iter().map(|node| node.position).collect();
        state.sync(&players, edges, "server");
        assert_eq!(
            positions,
            state
                .nodes
                .iter()
                .map(|node| node.position)
                .collect::<Vec<_>>()
        );
        state.sync(&[], vec![], "server");
        assert!(state.nodes.is_empty());
        assert!(state.edges.is_empty());
    }

    #[test]
    fn dense_friend_groups_remain_separated_and_finite() {
        let players: Vec<_> = (0..24)
            .map(|id| Player {
                steamid: SteamID::from_u64(id),
                ..Default::default()
            })
            .collect();
        let refs: Vec<_> = players.iter().collect();
        let edges = (0..24)
            .flat_map(|a| {
                (a + 1..24)
                    .filter(move |b| a / 6 == b / 6)
                    .map(move |b| (a, b))
            })
            .collect();
        let mut state = OverviewState::default();
        state.sync(&refs, edges, "dense");
        for _ in 0..180 {
            state.advance_layout(1.0 / 60.0, None);
        }
        assert!(state.settling.is_none());
        for (a, node) in state.nodes.iter().enumerate() {
            assert!(node.position.is_finite());
            for other in &state.nodes[a + 1..] {
                assert!(
                    !Rect::from_center_size(node.position, CARD_SIZE)
                        .intersects(Rect::from_center_size(other.position, CARD_SIZE))
                );
            }
        }
    }

    fn positioned_graph(positions: &[Pos2], edges: Vec<(usize, usize)>) -> OverviewState {
        OverviewState {
            nodes: positions
                .iter()
                .enumerate()
                .map(|(id, &position)| Node {
                    steamid: SteamID::from_u64(id as u64),
                    position,
                    velocity: Vec2::ZERO,
                })
                .collect(),
            edges,
            ..Default::default()
        }
    }

    #[test]
    fn card_repulsion_fades_to_zero_at_the_edge_gap_limit() {
        let force_at_gap = |gap| card_repulsion(vec2(CARD_SIZE.x + gap, 0.0), CARD_SIZE);
        let nearby = force_at_gap(30.0);
        let near_limit = force_at_gap(NODE_REPULSION_RANGE - 1.0);
        assert!(nearby.x > near_limit.x && near_limit.x > 0.0);
        assert_eq!(force_at_gap(NODE_REPULSION_RANGE), Vec2::ZERO);
        assert_eq!(force_at_gap(NODE_REPULSION_RANGE + 200.0), Vec2::ZERO);
        assert!(force_at_gap(-10.0).x > nearby.x);
    }

    #[test]
    fn layout_stops_after_consecutive_quiet_frames() {
        let mut state = positioned_graph(&[Pos2::ZERO], vec![]);
        state.restart_layout();
        for _ in 1..SETTLED_FRAMES {
            assert!(state.advance_layout(1.0 / 60.0, None));
        }
        assert!(!state.advance_layout(1.0 / 60.0, None));
        assert!(state.settling.is_none());
    }

    #[test]
    fn center_pull_stops_at_time_limit_and_resumes_after_a_drag() {
        let mut state = positioned_graph(&[egui::pos2(600.0, 0.0)], vec![]);
        let dt = 1.0 / 60.0;
        state.restart_layout();
        for _ in 0..((SETTLING_LIMIT / dt).ceil() as usize + 1) {
            state.advance_layout(dt, None);
        }
        let settled = state.nodes[0].position;
        assert!(settled.x < 600.0);
        assert!(state.settling.is_none());

        state.fit();
        for _ in 0..60 {
            assert!(!state.advance_layout(dt, None));
        }
        assert_eq!(state.nodes[0].position, settled);

        state.nodes[0].position.x += 50.0;
        let dragged_to = state.nodes[0].position;
        assert!(state.advance_layout(dt, Some(0)));
        assert_eq!(state.nodes[0].position, dragged_to);
        assert!(state.advance_layout(dt, None));
        assert!(state.nodes[0].position.x < dragged_to.x);
    }

    #[test]
    fn unconnected_nodes_repel_without_springs_and_leave_space_between_card_edges() {
        for width in [CARD_SIZE.x, CARD_SIZE.x + 200.0] {
            let positions = [
                egui::pos2(-(width + 51.0) / 2.0, 0.0),
                egui::pos2((width + 51.0) / 2.0, 0.0),
            ];
            let mut isolated = positioned_graph(&positions, vec![]);
            let mut friends = positioned_graph(&positions, vec![(0, 1)]);
            isolated.card_size.x = width;
            friends.card_size.x = width;
            isolated.step(1.0 / 60.0, None);
            friends.step(1.0 / 60.0, None);
            assert!(isolated.nodes[1].velocity.x > 0.0);
            assert!(isolated.nodes[0].velocity.x < 0.0);
            assert!((isolated.nodes[0].velocity + isolated.nodes[1].velocity).length() < 0.001);
            for _ in 0..1200 {
                isolated.step(1.0 / 60.0, None);
                friends.step(1.0 / 60.0, None);
            }
            let isolated_gap = isolated.nodes[1].position.x - isolated.nodes[0].position.x - width;
            let friends_gap = friends.nodes[1].position.x - friends.nodes[0].position.x - width;
            assert!(isolated_gap > 100.0, "width={width}, gap={isolated_gap}");
            assert!(isolated_gap > friends_gap + 25.0);
        }
    }

    #[test]
    fn disjoint_friend_groups_keep_a_visible_gap() {
        let mut state = positioned_graph(
            &[
                egui::pos2(-170.0, -45.0),
                egui::pos2(170.0, -45.0),
                egui::pos2(-170.0, 45.0),
                egui::pos2(170.0, 45.0),
            ],
            vec![(0, 1), (2, 3)],
        );
        for _ in 0..1800 {
            state.step(1.0 / 60.0, None);
        }
        let bounds = |a: usize, b: usize| {
            Rect::from_center_size(state.nodes[a].position, state.card_size).union(
                Rect::from_center_size(state.nodes[b].position, state.card_size),
            )
        };
        let first = bounds(0, 1);
        let second = bounds(2, 3);
        assert!(
            !first.expand(30.0).intersects(second.expand(30.0)),
            "Friend groups should stay visibly separated: {first:?}, {second:?}"
        );
    }

    #[test]
    fn layout_untangles_crossing_edges_and_clears_obstructing_cards() {
        let mut crossed = positioned_graph(
            &[
                egui::pos2(-220.0, -140.0),
                egui::pos2(220.0, 140.0),
                egui::pos2(-220.0, 140.0),
                egui::pos2(220.0, -140.0),
            ],
            vec![(0, 1), (2, 3)],
        );
        assert!(
            crossing(
                crossed.nodes[0].position,
                crossed.nodes[1].position,
                crossed.nodes[2].position,
                crossed.nodes[3].position
            )
            .is_some()
        );
        let mut blocked = positioned_graph(
            &[egui::pos2(-260.0, 0.0), egui::pos2(260.0, 0.0), Pos2::ZERO],
            vec![(0, 1)],
        );
        for _ in 0..900 {
            crossed.step(1.0 / 60.0, None);
            blocked.step(1.0 / 60.0, None);
        }
        assert!(
            crossing(
                crossed.nodes[0].position,
                crossed.nodes[1].position,
                crossed.nodes[2].position,
                crossed.nodes[3].position
            )
            .is_none()
        );
        assert!(
            segment_rect_interval(
                blocked.nodes[0].position,
                blocked.nodes[1].position,
                Rect::from_center_size(blocked.nodes[2].position, CARD_SIZE)
            )
            .is_none()
        );
    }

    #[test]
    fn incident_edges_do_not_penalize_their_own_cards_or_shared_endpoints() {
        let state = positioned_graph(
            &[
                Pos2::ZERO,
                egui::pos2(300.0, -100.0),
                egui::pos2(300.0, 100.0),
            ],
            vec![(0, 1), (0, 2)],
        );
        let mut forces = vec![Vec2::ZERO; 3];
        state.add_avoidance_forces(&mut forces);
        assert!(forces.iter().all(|force| *force == Vec2::ZERO));
    }

    #[test]
    fn avoidance_cost_for_sparse_and_dense_servers() {
        for (count, dense) in [(32, false), (32, true), (64, true)] {
            let positions: Vec<_> = (0..count)
                .map(|index| {
                    let angle = index as f32 * std::f32::consts::TAU / count as f32;
                    Pos2::ZERO + vec2(angle.cos(), angle.sin()) * 700.0
                })
                .collect();
            let edges = (0..count)
                .flat_map(|a| {
                    (a + 1..count)
                        .filter(move |&b| dense || b - a <= 2)
                        .map(move |b| (a, b))
                })
                .collect();
            let mut state = positioned_graph(&positions, edges);
            let mut forces = vec![Vec2::ZERO; count];
            let start = std::time::Instant::now();
            for _ in 0..300 {
                forces.fill(Vec2::ZERO);
                state.add_avoidance_forces(&mut forces);
                state.avoidance_cursor += AVOIDANCE_BUDGET;
                std::hint::black_box(&forces);
            }
            eprintln!(
                "{count} players, {} edges: {:.3} ms/avoidance update",
                state.edges.len(),
                start.elapsed().as_secs_f64() * 1000.0 / 300.0
            );
            assert!(forces.iter().all(|force| force.is_finite()));
        }
    }

    #[test]
    fn former_friendship_is_dashed_and_exposes_the_detection_time() {
        let players: Vec<_> = (1..=4)
            .map(|id| Player {
                steamid: SteamID::from_u64(id),
                former_friends: (id == 3)
                    .then(|| (SteamID::from_u64(4), 1_700_000_000))
                    .into_iter()
                    .collect(),
                ..Default::default()
            })
            .collect();
        let players: Vec<_> = players.iter().collect();
        let state = positioned_graph(
            &[
                egui::pos2(150.0, 100.0),
                egui::pos2(650.0, 100.0),
                egui::pos2(150.0, 300.0),
                egui::pos2(650.0, 300.0),
            ],
            vec![(0, 1), (2, 3)],
        );
        let ctx = egui::Context::default();
        ctx.global_style_mut(|style| {
            style.interaction.tooltip_delay = 0.0;
            style.interaction.show_tooltips_only_when_still = false;
        });
        let frame = |events| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
                events,
                ..Default::default()
            };
            super::super::tests::run_ui(&ctx, input, |root| {
                egui::CentralPanel::default().show(root, |ui| {
                    paint_connections(ui, &state, &players);
                });
            })
        };
        let output = frame(vec![]);
        let spans = |y| {
            output
                .shapes
                .iter()
                .filter_map(move |shape| match shape.shape {
                    egui::Shape::LineSegment { points: [a, b], .. } if a.y == y && b.y == y => {
                        Some((b.x - a.x).abs())
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(spans(100.0), [210.0]);
        let dashes = spans(300.0);
        assert!(dashes.len() > 1);
        assert!(dashes.iter().sum::<f32>() < 210.0);

        frame(vec![egui::Event::PointerMoved(egui::pos2(400.0, 300.0))]);
        let tooltip = super::super::friend_list::removed_tooltip(1_700_000_000);
        assert!(frame(vec![]).shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == tooltip)
        }));
    }

    #[test]
    fn canvas_renders_and_selects_players_in_transformed_scene() {
        use crate::{appbus::AppBus, models::app_settings::AppSettings};
        use diesel::{
            SqliteConnection,
            r2d2::{ConnectionManager, Pool},
        };
        use std::sync::{Arc, Mutex};

        let settings = AppSettings::default();
        let bus = Arc::new(Mutex::new(AppBus::new(settings.self_steamid64)));
        let pool = Pool::builder()
            .max_size(1)
            .build(ConnectionManager::<SqliteConnection>::new(":memory:"))
            .unwrap();
        let mut app = AppWin::new(&settings, &bus, Arc::new(pool));
        app.lobby = lobby();
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut point = Pos2::ZERO;
        for frame in 0..4 {
            let events = match frame {
                2 | 3 => vec![
                    egui::Event::PointerMoved(point),
                    egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Primary,
                        pressed: frame == 2,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                _ => vec![],
            };
            let output = super::super::tests::run_ui(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0))),
                    events,
                    ..Default::default()
                },
                |root_ui| {
                    let ctx = &root_ui.ctx().clone();
                    egui::CentralPanel::default().show(root_ui, |ui| {
                        let layer = egui::LayerId::new(
                            ui.layer_id().order,
                            ui.scope_id().with("scene_area"),
                        );
                        show(&mut app, ui);
                        point = ctx.layer_transform_to_global(layer).unwrap()
                            * app.overview.nodes[0].position;
                    });
                },
            );
            for primitive in ctx.tessellate(output.shapes, output.pixels_per_point) {
                if let egui::epaint::Primitive::Mesh(mesh) = primitive.primitive {
                    assert!(mesh.vertices.iter().all(|vertex| vertex.pos.is_finite()));
                }
            }
        }
        assert_eq!(app.selected_player, Some(SteamID::from_u64(1)));
    }
}
