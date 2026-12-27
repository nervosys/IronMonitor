//! Shared DeweyGUI header for the desktop window and its agent transport.

use std::io::{self, BufRead, Write};

use dewey::agent::protocol::{AgentRequest, AgentResponse, RequestEnvelope};
use dewey::agent::session::AgentSession;
use dewey::event::HitMap;
use dewey::prelude::{
    Button, Color, Frame, Label, OntologyRegistry, Painter, Position, Rect, SemanticRole, Size,
    TextStyle, UiNode, UiTree, Widget,
};

use super::app::Tab;
use super::theme::{self, CyberColors};

const SETTINGS_ID: &str = "gui.settings";
const TAB_HEIGHT: f32 = 28.0;
const TITLE_HEIGHT: f32 = 34.0;
const MARGIN: f32 = 10.0;

#[derive(Clone, Copy)]
struct TabItem {
    tab: Tab,
    name: &'static str,
    label: &'static str,
}

const TABS: &[TabItem] = &[
    TabItem {
        tab: Tab::Inference,
        name: "inference",
        label: "Inference",
    },
    TabItem {
        tab: Tab::Agents,
        name: "agents",
        label: "Agents",
    },
    TabItem {
        tab: Tab::Overview,
        name: "overview",
        label: "Overview",
    },
    TabItem {
        tab: Tab::Cpu,
        name: "cpu",
        label: "CPU",
    },
    TabItem {
        tab: Tab::Accelerators,
        name: "accelerators",
        label: "Accelerators",
    },
    TabItem {
        tab: Tab::Memory,
        name: "memory",
        label: "Memory",
    },
    TabItem {
        tab: Tab::Disk,
        name: "disk",
        label: "Disk",
    },
    TabItem {
        tab: Tab::Processes,
        name: "processes",
        label: "Processes",
    },
    TabItem {
        tab: Tab::Network,
        name: "network",
        label: "Network",
    },
    TabItem {
        tab: Tab::Connections,
        name: "connections",
        label: "Sockets",
    },
    TabItem {
        tab: Tab::NetworkTools,
        name: "tools",
        label: "Tools",
    },
    TabItem {
        tab: Tab::Peripherals,
        name: "peripherals",
        label: "Peripherals",
    },
    TabItem {
        tab: Tab::SystemInfo,
        name: "system",
        label: "System",
    },
    TabItem {
        tab: Tab::Profiles,
        name: "profiles",
        label: "Profiles",
    },
    TabItem {
        tab: Tab::AIAssistant,
        name: "ai",
        label: "AI",
    },
];

pub(super) fn tab_by_name(name: &str) -> Result<Tab, Vec<&'static str>> {
    TABS.iter()
        .find(|item| item.name.eq_ignore_ascii_case(name))
        .map(|item| item.tab)
        .ok_or_else(|| TABS.iter().map(|item| item.name).collect())
}

#[derive(Clone, Copy)]
struct Navigation {
    tab: Tab,
    settings_open: bool,
}

impl Navigation {
    fn click(&mut self, id: &str) -> bool {
        if id == SETTINGS_ID {
            self.settings_open = !self.settings_open;
        } else if let Some(tab) = id
            .strip_prefix("gui.tab.")
            .and_then(|name| tab_by_name(name).ok())
        {
            self.tab = tab;
        } else {
            return false;
        }
        true
    }
}

struct HeaderLayout {
    width: f32,
    height: f32,
    tabs: Vec<(TabItem, Rect)>,
    settings: Rect,
    host: Rect,
}

impl HeaderLayout {
    fn new(width: f32) -> Self {
        let right = (width - MARGIN).max(MARGIN);
        let mut x = MARGIN;
        let mut y = TITLE_HEIGHT;
        let mut tabs = Vec::with_capacity(TABS.len());
        for &item in TABS {
            let tab_width = ((item.label.len() as f32 * 7.6) + 20.0).min((right - MARGIN).max(0.0));
            if x > MARGIN && x + tab_width > right {
                x = MARGIN;
                y += TAB_HEIGHT;
            }
            tabs.push((item, Rect::new(x, y, tab_width, TAB_HEIGHT)));
            x += tab_width;
        }
        let settings = Rect::new((right - 72.0).max(MARGIN), 0.0, 72.0, TITLE_HEIGHT);
        let host = Rect::new((settings.x - 250.0).max(145.0), 0.0, 0.0, TITLE_HEIGHT);
        let host = Rect {
            width: (settings.x - host.x - 8.0).max(0.0),
            ..host
        };
        Self {
            width,
            height: y + TAB_HEIGHT + 3.0,
            tabs,
            settings,
            host,
        }
    }

    fn area(&self) -> Rect {
        Rect::new(0.0, 0.0, self.width, self.height)
    }
}

#[derive(Clone, Copy)]
struct Palette {
    accent: Color,
    primary: Color,
    secondary: Color,
    separator: Color,
}

impl Palette {
    fn cyber() -> Self {
        Self {
            accent: dewey_color(CyberColors::CYAN),
            primary: dewey_color(CyberColors::TEXT_PRIMARY),
            secondary: dewey_color(CyberColors::TEXT_SECONDARY),
            separator: dewey_color(CyberColors::BORDER),
        }
    }

    fn native(ctx: &egui::Context) -> Self {
        Self {
            accent: dewey_color(theme::text_color(ctx, CyberColors::CYAN)),
            primary: dewey_color(theme::text_color(ctx, CyberColors::TEXT_PRIMARY)),
            secondary: dewey_color(theme::text_color(ctx, CyberColors::TEXT_SECONDARY)),
            separator: dewey_color(theme::color(ctx, CyberColors::BORDER)),
        }
    }

    fn hover(self, at: Option<Position>, bounds: Rect) -> Color {
        if at.is_some_and(|at| {
            (bounds.x..bounds.x + bounds.width).contains(&at.x)
                && (bounds.y..bounds.y + bounds.height).contains(&at.y)
        }) {
            Color {
                a: 0.10,
                ..self.accent
            }
        } else {
            Color::TRANSPARENT
        }
    }
}

fn render_header(
    frame: &mut Frame<'_>,
    layout: &HeaderLayout,
    navigation: Navigation,
    palette: Palette,
    host: Option<&str>,
    pointer: Option<Position>,
) {
    Label::new("IronMonitor")
        .agent_id("gui.title")
        .fg(palette.primary)
        .text_size(19.0)
        .render(Rect::new(MARGIN, 0.0, 136.0, TITLE_HEIGHT), frame);

    if let Some(host) = host.filter(|_| layout.host.width > 16.0) {
        let style = TextStyle::new().size(11.5).color(palette.secondary);
        let text = fit_text(frame.painter(), host, &style, layout.host.width - 8.0);
        Label::new(text)
            .agent_id("gui.host")
            .fg(palette.secondary)
            .text_size(11.5)
            .render(layout.host, frame);
    }

    Button::new("Settings")
        .agent_id(SETTINGS_ID)
        .fg(if navigation.settings_open {
            palette.accent
        } else {
            palette.secondary
        })
        .bg(palette.hover(pointer, layout.settings))
        .text_size(12.0)
        .render(layout.settings, frame);

    for &(item, bounds) in &layout.tabs {
        let selected = item.tab == navigation.tab;
        Button::new(item.label)
            .agent_id(format!("gui.tab.{}", item.name))
            .fg(if selected {
                palette.accent
            } else {
                palette.secondary
            })
            .bg(palette.hover(pointer, bounds))
            .text_size(13.0)
            .render(bounds, frame);
        if selected {
            let y = bounds.y + bounds.height - 2.0;
            frame.painter().line(
                Position::new(bounds.x + 7.0, y),
                Position::new(bounds.x + bounds.width - 7.0, y),
                palette.accent,
                2.0,
            );
        }
    }

    let line_y = layout.height - 1.0;
    frame.painter().line(
        Position::new(MARGIN, line_y),
        Position::new((layout.width - MARGIN).max(MARGIN), line_y),
        palette.separator,
        1.0,
    );

    for mut node in frame.take_nodes() {
        if let Some(id) = node.agent_id.as_deref() {
            if id == SETTINGS_ID {
                node.state["expanded"] = navigation.settings_open.into();
            } else if let Some(tab) = id
                .strip_prefix("gui.tab.")
                .and_then(|name| tab_by_name(name).ok())
            {
                node.state["selected"] = (tab == navigation.tab).into();
            }
        }
        frame.register_widget(node);
    }
}

fn fit_text(painter: &dyn Painter, text: &str, style: &TextStyle, width: f32) -> String {
    if painter.measure_text(text, style).width <= width {
        return text.to_string();
    }
    let mut shortened = text.to_string();
    while shortened.pop().is_some() {
        let candidate = format!("{shortened}…");
        if painter.measure_text(&candidate, style).width <= width {
            return candidate;
        }
    }
    String::new()
}

pub(super) fn draw_native(ui: &mut egui::Ui, tab: &mut Tab, show_settings: &mut bool, host: &str) {
    let layout = HeaderLayout::new(ui.available_width());
    let (area, _) = ui.allocate_exact_size(
        egui::vec2(layout.width, layout.height),
        egui::Sense::hover(),
    );
    let mut paint = EguiPainter {
        inner: ui.painter_at(area),
        origin: area.min,
        clips: Vec::new(),
    };
    let pointer = ui
        .input(|input| input.pointer.hover_pos())
        .map(|pos| Position::new(pos.x - area.min.x, pos.y - area.min.y));
    let mut hit_map = HitMap::new();
    let mut frame = Frame::new(layout.area(), &mut hit_map, &mut paint);
    let mut navigation = Navigation {
        tab: *tab,
        settings_open: *show_settings,
    };
    render_header(
        &mut frame,
        &layout,
        navigation,
        Palette::native(ui.ctx()),
        Some(host),
        pointer,
    );

    // Use the Dewey nodes' bounds and IDs for desktop input as well as agent input.
    for node in frame.take_nodes() {
        if node.role != SemanticRole::Action {
            continue;
        }
        let (Some(id), Some(bounds)) = (node.agent_id, node.bounds) else {
            continue;
        };
        let rect = egui::Rect::from_min_size(
            area.min + egui::vec2(bounds.x, bounds.y),
            egui::vec2(bounds.width, bounds.height),
        );
        let response = ui.interact(rect, ui.make_persistent_id(&id), egui::Sense::click());
        let label = node.state["label"].as_str().unwrap_or(&id);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
        if response.has_focus() {
            ui.painter().hline(
                (rect.left() + 7.0)..=(rect.right() - 7.0),
                rect.bottom() - 2.0,
                egui::Stroke::new(1.0_f32, theme::text_color(ui.ctx(), CyberColors::CYAN)),
            );
        }
        if response.clicked() {
            navigation.click(&id);
        }
    }
    *tab = navigation.tab;
    *show_settings = navigation.settings_open;
}

struct EguiPainter {
    inner: egui::Painter,
    origin: egui::Pos2,
    clips: Vec<egui::Painter>,
}

impl EguiPainter {
    fn pos(&self, point: Position) -> egui::Pos2 {
        self.origin + egui::vec2(point.x, point.y)
    }

    fn rect(&self, rect: Rect) -> egui::Rect {
        egui::Rect::from_min_size(
            self.pos(Position::new(rect.x, rect.y)),
            egui::vec2(rect.width, rect.height),
        )
    }
}

fn dewey_color(color: egui::Color32) -> Color {
    let [r, g, b, a] = color.to_srgba_unmultiplied().map(|v| f32::from(v) / 255.0);
    Color::rgba(r, g, b, a)
}

fn egui_color(color: Color) -> egui::Color32 {
    let [r, g, b, a] = [color.r, color.g, color.b, color.a].map(|v| (v * 255.0).round() as u8);
    egui::Color32::from_rgba_unmultiplied(r, g, b, a)
}

impl Painter for EguiPainter {
    fn fill_rect(&mut self, rect: Rect, color: Color, radius: f32) {
        self.inner
            .rect_filled(self.rect(rect), radius, egui_color(color));
    }

    fn stroke_rect(&mut self, rect: Rect, color: Color, width: f32, radius: f32) {
        self.inner.rect_stroke(
            self.rect(rect),
            radius,
            (width, egui_color(color)),
            egui::StrokeKind::Inside,
        );
    }

    fn fill_circle(&mut self, center: Position, radius: f32, color: Color) {
        self.inner
            .circle_filled(self.pos(center), radius, egui_color(color));
    }

    fn stroke_circle(&mut self, center: Position, radius: f32, color: Color, width: f32) {
        self.inner
            .circle_stroke(self.pos(center), radius, (width, egui_color(color)));
    }

    fn line(&mut self, from: Position, to: Position, color: Color, width: f32) {
        self.inner
            .line_segment([self.pos(from), self.pos(to)], (width, egui_color(color)));
    }

    fn text(&mut self, pos: Position, text: &str, style: &TextStyle) {
        self.inner.text(
            self.pos(pos),
            egui::Align2::LEFT_TOP,
            text,
            egui::FontId::proportional(style.font_size),
            egui_color(style.color),
        );
    }

    fn measure_text(&self, text: &str, style: &TextStyle) -> Size {
        let size = self
            .inner
            .layout_no_wrap(
                text.to_string(),
                egui::FontId::proportional(style.font_size),
                egui_color(style.color),
            )
            .size();
        Size::new(size.x, size.y)
    }

    fn push_clip(&mut self, rect: Rect) {
        self.clips.push(self.inner.clone());
        self.inner = self.inner.with_clip_rect(self.rect(rect));
    }

    fn pop_clip(&mut self) {
        if let Some(painter) = self.clips.pop() {
            self.inner = painter;
        }
    }
}

pub(super) fn run_agent(tab: &str) -> Result<(), Box<dyn std::error::Error>> {
    let tab = tab_by_name(tab)
        .map_err(|names| format!("unknown GUI tab {tab:?}; expected {}", names.join(", ")))?;
    serve_agent(
        Navigation {
            tab,
            settings_open: false,
        },
        io::stdin().lock(),
        io::stdout().lock(),
    )?;
    Ok(())
}

fn serve_agent(
    mut navigation: Navigation,
    input: impl BufRead,
    mut output: impl Write,
) -> io::Result<()> {
    let layout = HeaderLayout::new(1240.0);
    let mut session = AgentSession::new();
    let mut registry = OntologyRegistry::new();
    registry.register(&Button::new(""));
    registry.register(&Label::new(""));
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let (response, quit) = match serde_json::from_str::<RequestEnvelope>(&line) {
            Ok(envelope) => handle_request(
                &mut session,
                &mut registry,
                &layout,
                &mut navigation,
                envelope,
            ),
            Err(error) => (
                AgentResponse::err(format!("invalid Dewey request: {error}")),
                false,
            ),
        };
        serde_json::to_writer(&mut output, &response)?;
        output.write_all(b"\n")?;
        output.flush()?;
        if quit {
            break;
        }
    }
    Ok(())
}

fn handle_request(
    session: &mut AgentSession,
    registry: &mut OntologyRegistry,
    layout: &HeaderLayout,
    navigation: &mut Navigation,
    envelope: RequestEnvelope,
) -> (AgentResponse, bool) {
    let mut hit_map = HitMap::new();
    let mut painter = dewey::paint::NullPainter;
    let mut frame = Frame::new(layout.area(), &mut hit_map, &mut painter);
    render_header(
        &mut frame,
        layout,
        *navigation,
        Palette::cyber(),
        None,
        None,
    );
    let mut root = UiNode::new("root", SemanticRole::Container);
    root.children = frame.take_nodes();
    registry.set_tree(UiTree::new(root));

    let (mut response, quit) = match &envelope.request {
        // The published Dewey runtime validates agent actions but delegates
        // their effects to its host. Here they use the same reducer as clicks.
        AgentRequest::ExecuteAction {
            agent_id, action, ..
        } => {
            let (response, quit) = session.process_request(&envelope.request, registry);
            if response.success && (action != "click" || !navigation.click(agent_id)) {
                (
                    AgentResponse::err("this GUI control does not handle that action"),
                    false,
                )
            } else {
                (response, quit)
            }
        }
        AgentRequest::QueryOntology { .. }
        | AgentRequest::GetSchema { .. }
        | AgentRequest::GetTree
        | AgentRequest::GetState { .. }
        | AgentRequest::Negotiate { .. }
        | AgentRequest::Ping
        | AgentRequest::Quit => session.process_request(&envelope.request, registry),
        _ => (
            AgentResponse::err("unsupported request for the IronMonitor navigation session"),
            false,
        ),
    };
    if let AgentRequest::Negotiate { .. } = &envelope.request {
        if let Some(data) = response.data.as_mut() {
            data["server_capabilities"] = serde_json::json!(["protocol_v2"]);
            if let Some(supported) = data["supported_capabilities"].as_array_mut() {
                supported.retain(|capability| capability == "protocol_v2");
            }
        }
    }
    response.id = envelope.id;
    (response, quit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_actions_change_the_discovered_tab_and_settings_state() {
        let requests = r#"
{"id":"tree","request":{"type":"get_tree"}}
{"id":"select","request":{"type":"execute_action","agent_id":"gui.tab.memory","action":"click"}}
{"id":"memory","request":{"type":"get_state","agent_id":"gui.tab.memory"}}
{"id":"inference","request":{"type":"get_state","agent_id":"gui.tab.inference"}}
{"id":"open","request":{"type":"execute_action","agent_id":"gui.settings","action":"click"}}
{"id":"settings","request":{"type":"get_state","agent_id":"gui.settings"}}
{"id":"invalid","request":{"type":"execute_action","agent_id":"gui.tab.memory","action":"set_text"}}
{"id":"quit","request":{"type":"quit"}}
"#;
        let mut output = Vec::new();
        serve_agent(
            Navigation {
                tab: Tab::Inference,
                settings_open: false,
            },
            requests.as_bytes(),
            &mut output,
        )
        .unwrap();
        let output = String::from_utf8(output).unwrap();
        let responses: Vec<serde_json::Value> = output
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(responses.len(), 8);
        assert!(responses[0]["data"].to_string().contains("gui.tab.memory"));
        assert_eq!(responses[1]["id"], "select");
        assert_eq!(responses[1]["success"], true);
        assert_eq!(responses[2]["data"]["state"]["selected"], true);
        assert_eq!(responses[3]["data"]["state"]["selected"], false);
        assert_eq!(responses[5]["data"]["state"]["expanded"], true);
        assert_eq!(responses[6]["success"], false);
    }

    #[test]
    fn desktop_click_uses_the_dewey_tab_bounds() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let mut tab = Tab::Inference;
        let mut settings_open = false;
        let mut target = egui::Pos2::ZERO;
        let mut draw = |events| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let layout = HeaderLayout::new(ui.available_width());
                        let (_, memory) = layout
                            .tabs
                            .iter()
                            .find(|(item, _)| item.tab == Tab::Memory)
                            .unwrap();
                        target = ui.next_widget_position()
                            + egui::vec2(
                                memory.x + memory.width / 2.0,
                                memory.y + memory.height / 2.0,
                            );
                        draw_native(ui, &mut tab, &mut settings_open, "test@windows");
                    });
                },
            );
            target
        };
        let target = draw(Vec::new());
        for pressed in [true, false] {
            draw(vec![
                egui::Event::PointerMoved(target),
                egui::Event::PointerButton {
                    pos: target,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        assert_eq!(tab, Tab::Memory);
        assert!(!settings_open);
    }
}
