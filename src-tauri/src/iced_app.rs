use crate::{
    ai, discord, librefm, library, listenbrainz, lyrics, marketplace, podcasts, spotify,
    sponsorblock, storage::Store, together, updates, ytmusic,
};
use iced::{
    application, border, theme,
    widget::{
        button, canvas, column, container, horizontal_rule, horizontal_space, image, row,
        scrollable, slider, text, text_input, vertical_rule,
    },
    Alignment, Background, Border, Color, Element, Length, Point, Rectangle, Shadow, Subscription,
    Task, Theme, Vector,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    path::PathBuf,
    sync::{Arc, OnceLock},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const APP_ICON_PNG: &[u8] = include_bytes!("../icons/128x128@2x.png");

const FALLBACK_CATEGORIES: [(&str, &str); 6] = [
    ("trending", "Trending"),
    ("global_top", "Global Top"),
    ("pop", "Pop"),
    ("hiphop", "Hip-Hop"),
    ("lofi", "Chill & Lo-Fi"),
    ("romantic", "Romance"),
];

const EQ_BAR_HEIGHTS: [f32; 12] = [7.0, 13.0, 9.0, 18.0, 11.0, 6.0, 15.0, 9.0, 19.0, 12.0, 7.0, 14.0];

#[derive(Clone, Copy)]
enum UiIcon {
    Play,
    Pause,
    Previous,
    Next,
    Heart,
    HeartFilled,
    Shuffle,
    Repeat,
    Back,
    Forward,
    ChevronDown,
    ChevronUp,
    Close,
    Music,
}

#[derive(Clone, Copy)]
struct IconCanvas {
    icon: UiIcon,
    color: Color,
}

impl canvas::Program<Message> for IconCanvas {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let scale = bounds.width.min(bounds.height) / 24.0;
        let offset_x = (bounds.width - 24.0 * scale) / 2.0;
        let offset_y = (bounds.height - 24.0 * scale) / 2.0;
        let pt = |x: f32, y: f32| Point::new(offset_x + x * scale, offset_y + y * scale);
        let color = self.color;
        let stroke = |width: f32| {
            canvas::Stroke::default()
                .with_color(color)
                .with_width(width * scale)
                .with_line_cap(canvas::LineCap::Round)
                .with_line_join(canvas::LineJoin::Round)
        };
        let line = |x1: f32, y1: f32, x2: f32, y2: f32| {
            canvas::Path::new(|builder| {
                builder.move_to(pt(x1, y1));
                builder.line_to(pt(x2, y2));
            })
        };
        let polyline = |points: &[(f32, f32)]| {
            canvas::Path::new(|builder| {
                if let Some((x, y)) = points.first() {
                    builder.move_to(pt(*x, *y));
                }
                for (x, y) in points.iter().skip(1) {
                    builder.line_to(pt(*x, *y));
                }
            })
        };

        match self.icon {
            UiIcon::Play => {
                let triangle = canvas::Path::new(|builder| {
                    builder.move_to(pt(7.5, 4.8));
                    builder.line_to(pt(19.5, 12.0));
                    builder.line_to(pt(7.5, 19.2));
                    builder.close();
                });
                frame.fill(&triangle, color);
                frame.stroke(&triangle, stroke(1.4));
            }
            UiIcon::Pause => {
                frame.stroke(&line(8.0, 5.5, 8.0, 18.5), stroke(3.4));
                frame.stroke(&line(16.0, 5.5, 16.0, 18.5), stroke(3.4));
            }
            UiIcon::Previous => {
                let triangle = canvas::Path::new(|builder| {
                    builder.move_to(pt(18.0, 5.0));
                    builder.line_to(pt(8.5, 12.0));
                    builder.line_to(pt(18.0, 19.0));
                    builder.close();
                });
                frame.fill(&triangle, color);
                frame.stroke(&triangle, stroke(1.2));
                frame.stroke(&line(5.5, 5.0, 5.5, 19.0), stroke(2.6));
            }
            UiIcon::Next => {
                let triangle = canvas::Path::new(|builder| {
                    builder.move_to(pt(6.0, 5.0));
                    builder.line_to(pt(15.5, 12.0));
                    builder.line_to(pt(6.0, 19.0));
                    builder.close();
                });
                frame.fill(&triangle, color);
                frame.stroke(&triangle, stroke(1.2));
                frame.stroke(&line(18.5, 5.0, 18.5, 19.0), stroke(2.6));
            }
            UiIcon::Heart | UiIcon::HeartFilled => {
                let heart = canvas::Path::new(|builder| {
                    builder.move_to(pt(12.0, 20.5));
                    builder.bezier_curve_to(pt(9.0, 18.4), pt(2.5, 14.0), pt(2.5, 8.7));
                    builder.bezier_curve_to(pt(2.5, 5.5), pt(4.9, 3.5), pt(7.8, 3.5));
                    builder.bezier_curve_to(pt(9.8, 3.5), pt(11.2, 4.6), pt(12.0, 6.1));
                    builder.bezier_curve_to(pt(12.8, 4.6), pt(14.2, 3.5), pt(16.2, 3.5));
                    builder.bezier_curve_to(pt(19.1, 3.5), pt(21.5, 5.5), pt(21.5, 8.7));
                    builder.bezier_curve_to(pt(21.5, 14.0), pt(15.0, 18.4), pt(12.0, 20.5));
                    builder.close();
                });
                if matches!(self.icon, UiIcon::HeartFilled) {
                    frame.fill(&heart, color);
                } else {
                    frame.stroke(&heart, stroke(1.9));
                }
            }
            UiIcon::Shuffle => {
                let path = canvas::Path::new(|builder| {
                    builder.move_to(pt(3.0, 7.0));
                    builder.line_to(pt(6.0, 7.0));
                    builder.bezier_curve_to(pt(9.5, 7.0), pt(11.5, 12.0), pt(14.5, 15.5));
                    builder.bezier_curve_to(pt(15.6, 16.8), pt(16.5, 17.0), pt(17.5, 17.0));
                    builder.line_to(pt(20.0, 17.0));
                    builder.move_to(pt(3.0, 17.0));
                    builder.line_to(pt(6.0, 17.0));
                    builder.bezier_curve_to(pt(8.5, 17.0), pt(10.0, 15.5), pt(11.5, 13.5));
                    builder.move_to(pt(16.5, 4.5));
                    builder.line_to(pt(20.0, 7.0));
                    builder.line_to(pt(16.5, 9.5));
                    builder.move_to(pt(16.5, 14.5));
                    builder.line_to(pt(20.0, 17.0));
                    builder.line_to(pt(16.5, 19.5));
                });
                frame.stroke(&path, stroke(1.9));
            }
            UiIcon::Repeat => {
                let path = canvas::Path::new(|builder| {
                    builder.move_to(pt(17.0, 2.5));
                    builder.line_to(pt(20.5, 6.0));
                    builder.line_to(pt(17.0, 9.5));
                    builder.move_to(pt(20.5, 6.0));
                    builder.line_to(pt(7.0, 6.0));
                    builder.bezier_curve_to(pt(4.5, 6.0), pt(2.5, 8.0), pt(2.5, 10.5));
                    builder.line_to(pt(2.5, 12.0));
                    builder.move_to(pt(7.0, 21.5));
                    builder.line_to(pt(3.5, 18.0));
                    builder.line_to(pt(7.0, 14.5));
                    builder.move_to(pt(3.5, 18.0));
                    builder.line_to(pt(17.0, 18.0));
                    builder.bezier_curve_to(pt(19.5, 18.0), pt(21.5, 16.0), pt(21.5, 13.5));
                    builder.line_to(pt(21.5, 12.0));
                });
                frame.stroke(&path, stroke(1.9));
            }
            UiIcon::Back => {
                let path = polyline(&[(11.0, 5.0), (4.0, 12.0), (11.0, 19.0)]);
                frame.stroke(&path, stroke(2.0));
                frame.stroke(&line(4.0, 12.0, 20.0, 12.0), stroke(2.0));
            }
            UiIcon::Forward => {
                let path = polyline(&[(13.0, 5.0), (20.0, 12.0), (13.0, 19.0)]);
                frame.stroke(&path, stroke(2.0));
                frame.stroke(&line(4.0, 12.0, 20.0, 12.0), stroke(2.0));
            }
            UiIcon::ChevronDown => {
                frame.stroke(&polyline(&[(6.0, 9.0), (12.0, 15.0), (18.0, 9.0)]), stroke(2.0));
            }
            UiIcon::ChevronUp => {
                frame.stroke(&polyline(&[(6.0, 15.0), (12.0, 9.0), (18.0, 15.0)]), stroke(2.0));
            }
            UiIcon::Close => {
                frame.stroke(&line(6.5, 6.5, 17.5, 17.5), stroke(2.0));
                frame.stroke(&line(17.5, 6.5, 6.5, 17.5), stroke(2.0));
            }
            UiIcon::Music => {
                frame.fill(&canvas::Path::circle(pt(7.0, 17.5), 2.4 * scale), color);
                frame.fill(&canvas::Path::circle(pt(16.5, 15.8), 2.4 * scale), color);
                frame.stroke(&line(9.4, 17.5, 9.4, 6.5), stroke(1.8));
                frame.stroke(&line(18.9, 15.8, 18.9, 4.8), stroke(1.8));
                frame.stroke(&polyline(&[(9.4, 6.5), (18.9, 4.8)]), stroke(1.8));
            }
        }
        vec![frame.into_geometry()]
    }
}

fn ui_icon(icon: UiIcon, size: f32, color: Color) -> Element<'static, Message> {
    canvas(IconCanvas { icon, color })
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
}

fn icon_text<'a>(
    icon: UiIcon,
    label: impl Into<String>,
    size: f32,
    color: Color,
) -> Element<'a, Message> {
    row![
        ui_icon(icon, size + 1.0, color),
        text(label.into()).size(size).color(color),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .into()
}

fn app_logo_handle() -> image::Handle {
    static LOGO: OnceLock<image::Handle> = OnceLock::new();
    LOGO.get_or_init(|| image::Handle::from_bytes(APP_ICON_PNG.to_vec()))
        .clone()
}

// ============================================================================
// TuneRust Signal Design System (exact parity with src/renderer/styles/globals.css)
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ThemeMode {
    Dark,
    Amoled,
    Light,
}

impl ThemeMode {
    fn from_str(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "light" => Self::Light,
            "amoled" => Self::Amoled,
            _ => Self::Dark,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Amoled => "amoled",
            Self::Light => "light",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Dark => "Signal Dark",
            Self::Amoled => "AMOLED Black",
            Self::Light => "Clean Light",
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct SignalPalette {
    surface: Color,
    surface_container: Color,
    surface_container_high: Color,
    surface_container_highest: Color,
    outline: Color,
    outline_variant: Color,
    on_surface: Color,
    on_surface_variant: Color,
    primary: Color,
    on_primary: Color,
    primary_container: Color,
    on_primary_container: Color,
    secondary: Color,
    tertiary: Color,
    error: Color,
    error_container: Color,
    on_error_container: Color,
    hero_bg: Color,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::from_rgb(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0)
}

const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color::from_rgba(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a)
}

fn with_alpha(color: Color, alpha: f32) -> Color {
    Color { a: alpha, ..color }
}

impl SignalPalette {
    fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self {
                surface: rgb(0x07, 0x07, 0x08),
                surface_container: rgb(0x0d, 0x0d, 0x10),
                surface_container_high: rgb(0x16, 0x16, 0x1a),
                surface_container_highest: rgb(0x21, 0x21, 0x27),
                outline: rgb(0x8a, 0x77, 0x6c),
                outline_variant: rgb(0x3a, 0x2c, 0x24),
                on_surface: rgb(0xff, 0xf3, 0xea),
                on_surface_variant: rgb(0xc7, 0xb1, 0xa3),
                primary: rgb(0xff, 0x7a, 0x2f),
                on_primary: rgb(0x1c, 0x0d, 0x05),
                primary_container: rgb(0x4a, 0x20, 0x0a),
                on_primary_container: rgb(0xff, 0xd7, 0xbd),
                secondary: rgb(0xff, 0xb0, 0x4a),
                tertiary: rgb(0xff, 0xd1, 0x66),
                error: rgb(0xff, 0x6b, 0x7a),
                error_container: rgba(0x52, 0x12, 0x18, 0.88),
                on_error_container: rgb(0xff, 0xc7, 0xcc),
                hero_bg: rgb(0x14, 0x0d, 0x08),
            },
            ThemeMode::Amoled => Self {
                surface: rgb(0x00, 0x00, 0x00),
                surface_container: rgb(0x07, 0x07, 0x08),
                surface_container_high: rgb(0x10, 0x0f, 0x10),
                surface_container_highest: rgb(0x1b, 0x18, 0x16),
                outline: rgb(0x9a, 0x83, 0x75),
                outline_variant: rgb(0x33, 0x25, 0x1d),
                on_surface: rgb(0xff, 0xf5, 0xed),
                on_surface_variant: rgb(0xc2, 0xac, 0x9e),
                primary: rgb(0xff, 0x7a, 0x2f),
                on_primary: rgb(0x1c, 0x0d, 0x05),
                primary_container: rgb(0x3d, 0x19, 0x07),
                on_primary_container: rgb(0xff, 0xd7, 0xbd),
                secondary: rgb(0xff, 0xb0, 0x4a),
                tertiary: rgb(0xff, 0xd1, 0x66),
                error: rgb(0xff, 0x6b, 0x7a),
                error_container: rgba(0x47, 0x10, 0x15, 0.92),
                on_error_container: rgb(0xff, 0xc7, 0xcc),
                hero_bg: rgb(0x0b, 0x06, 0x03),
            },
            ThemeMode::Light => Self {
                surface: rgb(0xff, 0xf8, 0xf2),
                surface_container: rgb(0xff, 0xff, 0xff),
                surface_container_high: rgb(0xf7, 0xec, 0xe3),
                surface_container_highest: rgb(0xef, 0xdf, 0xd2),
                outline: rgb(0x9a, 0x7b, 0x6b),
                outline_variant: rgb(0xe3, 0xcd, 0xbe),
                on_surface: rgb(0x1f, 0x14, 0x0d),
                on_surface_variant: rgb(0x6b, 0x55, 0x47),
                primary: rgb(0xd9, 0x54, 0x0f),
                on_primary: rgb(0xff, 0xff, 0xff),
                primary_container: rgb(0xff, 0xe0, 0xcc),
                on_primary_container: rgb(0x4a, 0x1b, 0x04),
                secondary: rgb(0xb4, 0x5f, 0x00),
                tertiary: rgb(0x9a, 0x5a, 0x00),
                error: rgb(0xba, 0x1a, 0x3c),
                error_container: rgb(0xff, 0xe0, 0xe5),
                on_error_container: rgb(0x4f, 0x06, 0x15),
                hero_bg: rgb(0xff, 0xef, 0xe2),
            },
        }
    }

    fn iced_theme(self, mode: ThemeMode) -> Theme {
        let name = match mode {
            ThemeMode::Dark => "TuneRust Signal Dark",
            ThemeMode::Amoled => "TuneRust AMOLED",
            ThemeMode::Light => "TuneRust Clean Light",
        };
        Theme::custom(
            name.to_string(),
            theme::Palette {
                background: self.surface,
                text: self.on_surface,
                primary: self.primary,
                success: self.secondary,
                danger: self.error,
            },
        )
    }
}

fn card_style(p: SignalPalette, radius: f32) -> container::Style {
    container::Style {
        background: Some(Background::Color(p.surface_container)),
        text_color: Some(p.on_surface),
        border: Border {
            color: with_alpha(p.outline_variant, 0.7),
            width: 1.0,
            radius: border::Radius::from(radius),
        },
        shadow: Shadow::default(),
    }
}

fn hero_style(p: SignalPalette) -> container::Style {
    container::Style {
        background: Some(Background::Color(p.hero_bg)),
        text_color: Some(p.on_surface),
        border: Border {
            color: with_alpha(p.primary, 0.28),
            width: 1.0,
            radius: border::Radius::from(18.0),
        },
        shadow: Shadow {
            color: with_alpha(p.primary, 0.08),
            offset: Vector::new(0.0, 8.0),
            blur_radius: 28.0,
        },
    }
}

fn stat_card_style(p: SignalPalette) -> container::Style {
    container::Style {
        background: Some(Background::Color(p.surface_container_high)),
        text_color: Some(p.on_surface),
        border: Border {
            color: with_alpha(p.outline_variant, 0.55),
            width: 1.0,
            radius: border::Radius::from(12.0),
        },
        shadow: Shadow::default(),
    }
}

fn sidebar_style(p: SignalPalette) -> container::Style {
    container::Style {
        background: Some(Background::Color(p.surface_container)),
        text_color: Some(p.on_surface),
        border: Border {
            color: with_alpha(p.outline_variant, 0.6),
            width: 0.0,
            radius: border::Radius::from(0.0),
        },
        shadow: Shadow::default(),
    }
}

fn player_bar_style(p: SignalPalette) -> container::Style {
    container::Style {
        background: Some(Background::Color(p.surface_container)),
        text_color: Some(p.on_surface),
        border: Border {
            color: with_alpha(p.outline_variant, 0.7),
            width: 0.0,
            radius: border::Radius::from(0.0),
        },
        shadow: Shadow {
            color: rgba(0, 0, 0, 0.28),
            offset: Vector::new(0.0, -4.0),
            blur_radius: 16.0,
        },
    }
}

fn primary_button_style(p: SignalPalette, radius: f32) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let bg = match status {
            button::Status::Hovered => with_alpha(p.primary, 0.88),
            button::Status::Pressed => with_alpha(p.primary, 0.76),
            button::Status::Disabled => p.surface_container_highest,
            button::Status::Active => p.primary,
        };
        let fg = if matches!(status, button::Status::Disabled) {
            p.on_surface_variant
        } else {
            p.on_primary
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: border::Radius::from(radius),
            },
            shadow: Shadow::default(),
        }
    }
}

fn secondary_button_style(p: SignalPalette, active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let (bg, border_color, fg) = if active {
            (
                with_alpha(p.primary, 0.14),
                with_alpha(p.primary, 0.45),
                p.primary,
            )
        } else {
            match status {
                button::Status::Hovered => (
                    p.surface_container_highest,
                    with_alpha(p.outline, 0.5),
                    p.on_surface,
                ),
                button::Status::Pressed => (
                    p.surface_container_high,
                    with_alpha(p.primary, 0.35),
                    p.on_surface,
                ),
                button::Status::Disabled => (
                    p.surface_container,
                    with_alpha(p.outline_variant, 0.4),
                    with_alpha(p.on_surface_variant, 0.5),
                ),
                button::Status::Active => (
                    p.surface_container_high,
                    with_alpha(p.outline_variant, 0.75),
                    p.on_surface,
                ),
            }
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                color: border_color,
                width: 1.0,
                radius: border::Radius::from(10.0),
            },
            shadow: Shadow::default(),
        }
    }
}

fn ghost_button_style(p: SignalPalette, active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let bg = if active {
            Some(Background::Color(with_alpha(p.primary, 0.12)))
        } else {
            match status {
                button::Status::Hovered => Some(Background::Color(p.surface_container_high)),
                button::Status::Pressed => Some(Background::Color(p.surface_container_highest)),
                _ => None,
            }
        };
        let border_color = if active {
            with_alpha(p.primary, 0.3)
        } else {
            Color::TRANSPARENT
        };
        let fg = if active {
            p.primary
        } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
            p.on_surface
        } else {
            p.on_surface_variant
        };
        button::Style {
            background: bg,
            text_color: fg,
            border: Border {
                color: border_color,
                width: 1.0,
                radius: border::Radius::from(10.0),
            },
            shadow: Shadow::default(),
        }
    }
}

fn danger_button_style(p: SignalPalette) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let bg = match status {
            button::Status::Hovered => with_alpha(p.error, 0.22),
            button::Status::Pressed => with_alpha(p.error, 0.32),
            _ => with_alpha(p.error, 0.1),
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: p.error,
            border: Border {
                color: with_alpha(p.error, 0.35),
                width: 1.0,
                radius: border::Radius::from(8.0),
            },
            shadow: Shadow::default(),
        }
    }
}

fn input_style(p: SignalPalette) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |_theme, status| {
        let border_color = match status {
            text_input::Status::Focused => p.primary,
            text_input::Status::Hovered => p.outline,
            _ => with_alpha(p.outline_variant, 0.85),
        };
        text_input::Style {
            background: Background::Color(p.surface_container_high),
            border: Border {
                color: border_color,
                width: 1.0,
                radius: border::Radius::from(10.0),
            },
            icon: p.on_surface_variant,
            placeholder: with_alpha(p.on_surface_variant, 0.7),
            value: p.on_surface,
            selection: with_alpha(p.primary, 0.32),
        }
    }
}

fn slider_style(p: SignalPalette, thin: bool) -> impl Fn(&Theme, slider::Status) -> slider::Style {
    move |_theme, status| {
        let active_color = match status {
            slider::Status::Hovered | slider::Status::Dragged => p.primary,
            slider::Status::Active => p.primary,
        };
        let radius = if thin {
            if matches!(status, slider::Status::Hovered | slider::Status::Dragged) {
                6.0
            } else {
                0.0
            }
        } else {
            6.0
        };
        slider::Style {
            rail: slider::Rail {
                backgrounds: (
                    Background::Color(active_color),
                    Background::Color(p.surface_container_highest),
                ),
                width: if thin { 4.0 } else { 4.0 },
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: border::Radius::from(999.0),
                },
            },
            handle: slider::Handle {
                shape: slider::HandleShape::Circle { radius },
                background: Background::Color(p.primary),
                border_width: if radius > 0.0 { 2.0 } else { 0.0 },
                border_color: p.surface_container,
            },
        }
    }
}

fn scrollable_style(p: SignalPalette) -> impl Fn(&Theme, scrollable::Status) -> scrollable::Style {
    move |_theme, status| {
        let scroller_color = match status {
            scrollable::Status::Hovered { .. } | scrollable::Status::Dragged { .. } => p.outline,
            scrollable::Status::Active => with_alpha(p.outline_variant, 0.8),
        };
        let rail = scrollable::Rail {
            background: None,
            border: Border::default(),
            scroller: scrollable::Scroller {
                color: scroller_color,
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: border::Radius::from(999.0),
                },
            },
        };
        scrollable::Style {
            container: container::Style::default(),
            vertical_rail: rail,
            horizontal_rail: rail,
            gap: None,
        }
    }
}

// ============================================================================
// Navigation, Domain Types, and Messages
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Home,
    Search,
    Spotify,
    Recap,
    Library,
    Podcasts,
    Marketplace,
    Settings,
}

impl Page {
    const ALL: [Self; 8] = [
        Self::Home,
        Self::Search,
        Self::Spotify,
        Self::Recap,
        Self::Library,
        Self::Podcasts,
        Self::Marketplace,
        Self::Settings,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Search => "Search",
            Self::Spotify => "Spotify",
            Self::Recap => "Recap",
            Self::Library => "Library",
            Self::Podcasts => "Podcasts",
            Self::Marketplace => "Marketplace",
            Self::Settings => "Settings",
        }
    }

    fn kicker(self) -> &'static str {
        match self {
            Self::Home => "Signal feed / personal audio",
            Self::Search => "Catalog / YouTube Music & local",
            Self::Spotify => "Bridge / Spotify library",
            Self::Recap => "Personal analytics / listening history",
            Self::Library => "Collection / folders & playlists",
            Self::Podcasts => "Feeds / Apple Podcasts & RSS",
            Self::Marketplace => "Add-ons / native TuneRust packages",
            Self::Settings => "System / appearance & integrations",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Home => "Curated feeds, live categories, and your local library.",
            Self::Search => "Search tracks, albums, artists, playlists, or local files.",
            Self::Spotify => "Connect Spotify and manage your Spotify bridge session.",
            Self::Recap => "A private look at what you have been listening to.",
            Self::Library => "Manage local music folders, favorites, and custom playlists.",
            Self::Podcasts => "Discover shows and inspect RSS episode feeds.",
            Self::Marketplace => "Native TuneRust themes and extensions.",
            Self::Settings => "Theme palette, Discord Rich Presence, ListenBrainz, Libre.fm, and updates.",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LibraryTab {
    Local,
    Favorites,
    Playlists,
}

impl LibraryTab {
    const ALL: [Self; 3] = [Self::Local, Self::Favorites, Self::Playlists];

    fn label(self) -> &'static str {
        match self {
            Self::Local => "Local",
            Self::Favorites => "Favorites",
            Self::Playlists => "Playlists",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SearchTab {
    Songs,
    Albums,
    Artists,
    Playlists,
    Local,
}

impl SearchTab {
    const ALL: [Self; 5] = [
        Self::Songs,
        Self::Albums,
        Self::Artists,
        Self::Playlists,
        Self::Local,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Songs => "Songs",
            Self::Albums => "Albums",
            Self::Artists => "Artists",
            Self::Playlists => "Playlists",
            Self::Local => "Local",
        }
    }

    fn yt_kind(self) -> Option<&'static str> {
        match self {
            Self::Albums => Some("album"),
            Self::Artists => Some("artist"),
            Self::Playlists => Some("playlist"),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SpotifyTab {
    Liked,
    Playlists,
}

impl SpotifyTab {
    const ALL: [Self; 2] = [Self::Liked, Self::Playlists];

    fn label(self) -> &'static str {
        match self {
            Self::Liked => "Liked Songs",
            Self::Playlists => "Playlists",
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SpotifyPlaylist {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    track_count: Option<u64>,
    #[serde(default)]
    thumbnail: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RecapPeriod {
    Month,
    Year,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SettingsTab {
    Appearance,
    Integrations,
    Data,
    About,
}

impl SettingsTab {
    const ALL: [Self; 4] = [
        Self::Appearance,
        Self::Integrations,
        Self::Data,
        Self::About,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Integrations => "Integrations",
            Self::Data => "Data & Sync",
            Self::About => "About",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Track {
    id: String,
    title: String,
    artist: String,
    #[serde(default)]
    album: Option<String>,
    #[serde(default)]
    thumbnail: Option<String>,
    #[serde(default)]
    duration: f64,
    #[serde(default = "local_source")]
    source: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stream_url: Option<String>,
}

fn local_source() -> String {
    "local".to_string()
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Playlist {
    id: String,
    name: String,
    #[serde(default)]
    tracks: Vec<Track>,
}

#[derive(Clone, Debug)]
struct ScanOutcome {
    tracks: Vec<Track>,
    errors: Vec<String>,
}

#[derive(Clone, Debug)]
struct CollectionItem {
    id: String,
    title: String,
    subtitle: String,
    thumbnail: String,
    kind: String,
}

#[derive(Clone, Debug)]
struct HomeShelf {
    title: String,
    items: Vec<CollectionItem>,
}

#[derive(Clone, Debug)]
struct UpdateNotice {
    version: String,
    url: String,
}

#[derive(Clone, Debug)]
enum ArtworkState {
    Loading,
    Loaded(image::Handle),
    Failed,
}

#[derive(Debug, Clone)]
enum Message {
    Navigate(Page),
    ToggleNowPlaying,
    ClearToast,
    DismissUpdate,

    // Home & YouTube Music
    LoadHomeFeed(String),
    HomeFeedLoaded(Result<Value, String>),
    SelectCategory(String),
    CategoryLoaded(String, Result<Vec<Value>, String>),
    OpenCollection(Page, CollectionItem),
    CollectionLoaded(Result<Value, String>),
    CloseCollection,

    // Search
    SearchChanged(String),
    SearchTabSelected(SearchTab),
    SubmitSearch,
    SearchSongsLoaded(Result<Value, String>),
    SearchCollectionsLoaded(Result<Value, String>),

    // Library & Playlists
    ChooseMusicFolder,
    RescanLibrary,
    LibraryScanComplete(ScanOutcome),
    ToggleFavorite(Track),
    LibraryTabSelected(LibraryTab),
    PlaylistNameChanged(String),
    CreatePlaylist,
    DeletePlaylist(String),
    OpenPlaylist(Option<String>),
    AddCurrentToPlaylist(String),
    RemoveTrackFromPlaylist(String, String),

    // Podcasts
    PodcastSearchChanged(String),
    PodcastSearch,
    PodcastSearchComplete(Result<Value, String>),
    OpenPodcastFeed(String),
    PodcastFeedComplete(Result<Value, String>),
    ClosePodcastFeed,
    SubscribePodcast(Value),
    UnsubscribePodcast(String),

    // Marketplace & Theme
    ApplyTheme(String),
    ToggleAddon(String, String),

    // Playback, Queue, Lyrics, SponsorBlock
    PlayTrack(Track),
    PlayFromList(Vec<Track>, usize),
    ShuffleList(Vec<Track>),
    TogglePlayback,
    SkipNext,
    SkipPrev,
    SeekChanged(f32),
    VolumeChanged(f32),
    LyricsLoaded(String, Result<Value, String>),
    SponsorBlockLoaded(String, Result<Value, String>),
    StreamReady(Track, Result<Vec<u8>, String>),
    PlaybackTick,

    // Spotify
    SpotifyConnect,
    SpotifyAuthResult(Result<Value, String>),
    SpotifyDisconnect,
    SpotifyDisconnectResult(Result<Value, String>),
    SpotifyTabSelected(SpotifyTab),
    SpotifyReloadLibrary,
    SpotifyLikedLoaded(Result<Value, String>),
    SpotifyPlaylistsLoaded(Result<Value, String>),
    SpotifyOpenPlaylist(SpotifyPlaylist),
    SpotifyBackToPlaylists,
    SpotifyPlaylistTracksLoaded(String, Result<Value, String>),
    SpotifyRefreshTick,
    SpotifyRefreshResult(Result<bool, String>),

    // YouTube Music account
    YouTubeCookieChanged(String),
    YouTubeConnect,
    YouTubeDisconnect,

    // AI lyrics translation
    AiProviderSelected(String),
    AiModelChanged(String),
    AiLanguageChanged(String),
    AiApiKeyChanged(String),
    AiSaveConfig,
    TranslateLyrics,
    LyricsTranslated(Result<Value, String>),
    ToggleTranslatedLyrics,

    // Together Mode
    TogetherJoinChanged(String),
    TogetherHost,
    TogetherStopHost,
    TogetherJoin,
    TogetherLeave,
    TogetherTick,

    // Backups & M3U
    ExportBackup,
    ImportBackup,
    ImportM3u,
    ExportM3u(String),

    // Recap
    RecapPeriodChanged(RecapPeriod),
    RecapShift(i32),

    // Settings & Integrations
    SettingsTabSelected(SettingsTab),
    ToggleDiscordRpc,
    DiscordResult(Result<Value, String>),
    ListenBrainzTokenChanged(String),
    ListenBrainzConnect,
    ListenBrainzConnectResult(Result<Value, String>),
    ListenBrainzLogout,
    LibreFmUserChanged(String),
    LibreFmPassChanged(String),
    LibreFmConnect,
    LibreFmConnectResult(Result<Value, String>),
    LibreFmLogout,
    CheckUpdates,
    UpdatesChecked(Result<Value, String>),
    OpenUrl(String),

    // Artwork
    ArtworkLoaded(String, Option<Vec<u8>>),
}

// ============================================================================
// Native Audio Engine (rodio)
// ============================================================================

#[derive(Default)]
struct AudioEngine {
    output: Option<rodio::MixerDeviceSink>,
    player: Option<rodio::Player>,
}

impl AudioEngine {
    fn play(&mut self, track: &Track) -> Result<(), String> {
        let path = track.path.as_deref().ok_or_else(|| {
            "This track has no local audio file; resolve it as a stream first.".to_string()
        })?;
        let file = File::open(path)
            .map_err(|error| format!("Could not open audio file {path}: {error}"))?;
        let decoder = rodio::Decoder::try_from(file)
            .map_err(|error| format!("Could not decode audio file {path}: {error}"))?;
        self.start_decoder(decoder)
    }

    fn play_bytes(&mut self, bytes: Vec<u8>, label: &str) -> Result<(), String> {
        if bytes.is_empty() {
            return Err(format!("The audio stream for {label} was empty."));
        }
        let decoder = rodio::Decoder::try_from(std::io::Cursor::new(bytes))
            .map_err(|error| format!("Could not decode the audio stream for {label}: {error}"))?;
        self.start_decoder(decoder)
    }

    fn start_decoder<R>(&mut self, decoder: rodio::Decoder<R>) -> Result<(), String>
    where
        R: std::io::Read + std::io::Seek + Send + Sync + 'static,
    {
        if self.output.is_none() {
            let mut output = rodio::DeviceSinkBuilder::open_default_sink()
                .map_err(|error| format!("Could not open an audio output device: {error}"))?;
            output.log_on_drop(false);
            self.output = Some(output);
        }
        if let Some(player) = &self.player {
            player.stop();
        }
        let output = self
            .output
            .as_ref()
            .ok_or_else(|| "Audio output device was not initialized".to_string())?;
        let player = rodio::Player::connect_new(output.mixer());
        player.append(decoder);
        player.play();
        self.player = Some(player);
        Ok(())
    }

    fn toggle(&self) -> Result<bool, String> {
        let player = self
            .player
            .as_ref()
            .ok_or_else(|| "Choose a local track before starting playback.".to_string())?;
        if player.is_paused() {
            player.play();
            Ok(true)
        } else {
            player.pause();
            Ok(false)
        }
    }

    fn seek(&self, seconds: f32) -> Result<(), String> {
        let player = self
            .player
            .as_ref()
            .ok_or_else(|| "No track is loaded.".to_string())?;
        player
            .try_seek(Duration::from_secs_f32(seconds.max(0.0)))
            .map_err(|error| format!("Could not seek in the current audio file: {error}"))
    }

    fn set_volume(&self, volume: f32) {
        if let Some(player) = &self.player {
            player.set_volume(volume.clamp(0.0, 1.0));
        }
    }

    fn position(&self) -> f32 {
        self.player
            .as_ref()
            .map(|player| player.get_pos().as_secs_f32())
            .unwrap_or_default()
    }

    fn is_playing(&self) -> bool {
        self.player
            .as_ref()
            .is_some_and(|player| !player.is_paused() && !player.empty())
    }

    fn is_finished(&self) -> bool {
        self.player
            .as_ref()
            .is_some_and(|player| player.empty() && !player.is_paused())
    }
}

// ============================================================================
// Application State
// ============================================================================

struct App {
    store: Option<Arc<Store>>,
    discord_state: Arc<discord::DiscordState>,
    listenbrainz_state: Arc<listenbrainz::ListenBrainzState>,
    librefm_state: Arc<librefm::LibreFmState>,
    spotify_state: Arc<spotify::SpotifyState>,

    page: Page,
    show_now_playing: bool,
    library_tab: LibraryTab,
    search_tab: SearchTab,
    settings_tab: SettingsTab,
    theme_mode: ThemeMode,

    // Library & Storage
    tracks: Vec<Track>,
    directories: Vec<String>,
    favorites: Vec<Track>,
    playlists: Vec<Playlist>,
    selected_playlist_id: Option<String>,
    playlist_name: String,
    scanning: bool,
    total_listening_seconds: f64,

    // Home / YTMusic
    home_chips: Vec<(String, String)>,
    home_mood_params: String,
    home_shelves: Vec<HomeShelf>,
    home_loading: bool,
    active_category: String,
    category_tracks: Vec<Track>,
    category_loading: bool,

    // Search & Collection drill-down
    search_query: String,
    search_submitted: String,
    search_tracks: Vec<Track>,
    search_collections: Vec<CollectionItem>,
    search_loading: bool,
    selected_collection: Option<(Page, CollectionItem)>,
    collection_tracks: Vec<Track>,
    collection_loading: bool,

    // Spotify
    spotify_connected: bool,
    spotify_user_label: Option<String>,
    spotify_user_avatar: Option<String>,
    spotify_busy: bool,
    spotify_refresh_busy: bool,
    spotify_refresh_failed: bool,
    spotify_tab: SpotifyTab,
    spotify_liked: Vec<Track>,
    spotify_liked_loading: bool,
    spotify_liked_loaded: bool,
    spotify_playlists: Vec<SpotifyPlaylist>,
    spotify_playlists_loading: bool,
    spotify_playlists_loaded: bool,
    spotify_selected_playlist: Option<SpotifyPlaylist>,
    spotify_playlist_tracks: Vec<Track>,
    spotify_playlist_loading: bool,
    spotify_error: Option<String>,

    // YouTube Music account
    youtube_connected: bool,
    youtube_cookie_input: String,

    // AI lyrics translation
    ai_provider: String,
    ai_model: String,
    ai_language: String,
    ai_api_key_input: String,
    ai_configured: bool,
    lyrics_translating: bool,
    translated_lines: Vec<String>,
    show_translated_lyrics: bool,
    translated_language: Option<String>,

    // Together Mode
    together_state: Arc<together::TogetherState>,
    together_join_input: String,
    together_hosting: bool,
    together_host_url: Option<String>,
    together_clients: usize,
    together_connected_url: Option<String>,
    together_remote_state: Option<Value>,
    together_status: Option<String>,

    // Backups & M3U
    backup_status: Option<String>,

    // Podcasts
    podcast_subscriptions: Vec<Value>,
    podcast_results: Vec<Value>,
    podcast_feed: Option<Value>,
    podcast_query: String,
    loading_podcasts: bool,

    // Marketplace
    installed_addons: Value,

    // Recap
    recap_period: RecapPeriod,
    recap_offset: i32,
    recap_data: Value,

    // Playback, Queue, Lyrics, SponsorBlock
    audio: AudioEngine,
    queue: Vec<Track>,
    queue_index: Option<usize>,
    current_track: Option<Track>,
    active_play_event_id: Option<String>,
    last_recorded_pos: f32,
    pending_listen_secs: f32,
    current_scrobbled: bool,
    lyrics: Option<Value>,
    lyrics_loading: bool,
    sponsor_segments: Vec<(f64, f64, String)>,
    playback_position: f32,
    volume: f32,
    is_playing: bool,
    pending_stream_id: Option<String>,
    stream_loading: bool,

    // Integrations & Updates
    discord_configured: bool,
    discord_rpc_enabled: bool,
    discord_presence_active: bool,
    listenbrainz_connected: bool,
    listenbrainz_username: String,
    listenbrainz_input_token: String,
    listenbrainz_busy: bool,
    librefm_connected: bool,
    librefm_username: String,
    librefm_input_user: String,
    librefm_input_pass: String,
    librefm_busy: bool,
    checking_updates: bool,
    update_status: Option<String>,
    update_notice: Option<UpdateNotice>,

    // Artwork cache
    artwork_cache: HashMap<String, ArtworkState>,

    // Toast / status message (message, is_error)
    toast: Option<(String, bool)>,
}

impl App {
    fn palette(&self) -> SignalPalette {
        SignalPalette::for_mode(self.theme_mode)
    }

    fn subscription(&self) -> Subscription<Message> {
        let playback = if self.current_track.is_some() {
            iced::time::every(Duration::from_millis(250)).map(|_| Message::PlaybackTick)
        } else {
            Subscription::none()
        };
        let together = if self.together_hosting || self.together_connected_url.is_some() {
            iced::time::every(Duration::from_secs(1)).map(|_| Message::TogetherTick)
        } else {
            Subscription::none()
        };
        let spotify = if self.spotify_connected {
            iced::time::every(Duration::from_secs(30)).map(|_| Message::SpotifyRefreshTick)
        } else {
            Subscription::none()
        };
        Subscription::batch(vec![playback, together, spotify])
    }

    fn sync_spotify_status(&mut self) {
        if let Ok(status) = self.spotify_state.status() {
            self.spotify_connected = status["connected"].as_bool().unwrap_or(false);
            if let Some(user) = status.get("user").filter(|user| user.is_object()) {
                let label = user["displayName"]
                    .as_str()
                    .filter(|value| !value.trim().is_empty())
                    .or_else(|| {
                        user["id"]
                            .as_str()
                            .filter(|value| !value.trim().is_empty())
                    })
                    .map(str::to_string);
                if label.is_some() {
                    self.spotify_user_label = label;
                }
                self.spotify_user_avatar = user["avatarUrl"]
                    .as_str()
                    .filter(|value| !value.trim().is_empty())
                    .map(str::to_string);
            }
        }
    }

    fn spotify_load_library(&mut self) -> Task<Message> {
        if !self.spotify_connected {
            return Task::none();
        }
        let Some(store) = self.store.clone() else {
            return Task::none();
        };
        self.spotify_error = None;
        self.spotify_refresh_failed = false;
        self.spotify_liked_loading = true;
        self.spotify_playlists_loading = true;
        let liked_state = Arc::clone(&self.spotify_state);
        let liked_store = Arc::clone(&store);
        let liked_task = Task::perform(
            async move {
                let limit = json!(50);
                spotify::liked_songs(&liked_state, &liked_store, Some(&limit), None).await
            },
            Message::SpotifyLikedLoaded,
        );
        let playlist_state = Arc::clone(&self.spotify_state);
        let playlist_store = Arc::clone(&store);
        let playlists_task = Task::perform(
            async move {
                let limit = json!(50);
                spotify::playlists(&playlist_state, &playlist_store, Some(&limit)).await
            },
            Message::SpotifyPlaylistsLoaded,
        );
        Task::batch(vec![liked_task, playlists_task])
    }

    fn spotify_avatar_task(&mut self) -> Task<Message> {
        self.spotify_user_avatar
            .clone()
            .map(|url| self.queue_artwork_tasks([url]))
            .unwrap_or_else(Task::none)
    }

    fn apply_saved_state(&mut self, state: &Value) {
        self.directories = string_array(&state["localDirectories"]);
        self.favorites = decode_array(state["favorites"].clone(), "favorites").unwrap_or_default();
        self.playlists = decode_array(state["playlists"].clone(), "playlists").unwrap_or_default();
        self.podcast_subscriptions = state["podcastSubscriptions"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        self.theme_mode =
            ThemeMode::from_str(state["preferences"]["theme"].as_str().unwrap_or("dark"));
        self.volume = state["preferences"]["volume"]
            .as_f64()
            .unwrap_or(0.8)
            .clamp(0.0, 1.0) as f32;
        self.discord_rpc_enabled = state["preferences"]["discordRpcEnabled"]
            .as_bool()
            .unwrap_or(true);
        self.total_listening_seconds = state["totalListeningSeconds"]
            .as_f64()
            .unwrap_or(0.0);
        self.installed_addons = json!({
            "themes": state["installedThemes"].as_array().cloned().unwrap_or_default(),
            "extensions": state["installedExtensions"].as_array().cloned().unwrap_or_default()
        });
    }

    fn reload_store_state(&mut self) {
        if let Some(store) = &self.store {
            match store.get_state() {
                Ok(state) => self.apply_saved_state(&state),
                Err(error) => self.set_toast(error, true),
            }
        }
    }

    fn together_playback_state(&self) -> Value {
        let track = self
            .current_track
            .as_ref()
            .and_then(|track| serde_json::to_value(track).ok())
            .unwrap_or(Value::Null);
        json!({
            "track": track,
            "isPlaying": self.is_playing,
            "position": self.playback_position,
            "updatedAt": std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis()
        })
    }

    fn broadcast_together_state(&mut self) {
        if self.together_hosting {
            let state = self.together_playback_state();
            let result = self.together_state.broadcast(&state);
            if let Some(clients) = result["clients"].as_u64() {
                self.together_clients = clients as usize;
            }
        }
    }

    fn sync_together_status(&mut self) {
        let status = self.together_state.status();
        self.together_hosting = status["hosting"].as_bool().unwrap_or(false);
        self.together_host_url = status["hostUrl"].as_str().map(str::to_string);
        self.together_clients = status["clients"].as_u64().unwrap_or(0) as usize;
        self.together_connected_url = status["connectedUrl"].as_str().map(str::to_string);
        self.together_remote_state = status["remoteState"]
            .as_object()
            .map(|_| status["remoteState"].clone());
        if let Some(error) = status["error"].as_str() {
            self.together_status = Some(error.to_string());
        }
    }

    fn reset_translation(&mut self) {
        self.translated_lines.clear();
        self.show_translated_lyrics = false;
        self.translated_language = None;
        self.lyrics_translating = false;
    }

    fn current_lyrics_lines(&self) -> Vec<String> {
        let Some(lyrics) = &self.lyrics else {
            return Vec::new();
        };
        let synced = lyrics["synced"].as_array().cloned().unwrap_or_default();
        if !synced.is_empty() {
            return synced
                .iter()
                .take(ai::MAX_TRANSLATION_LINES)
                .map(|line| line["text"].as_str().unwrap_or_default().to_string())
                .collect();
        }
        lyrics["plain"]
            .as_str()
            .unwrap_or_default()
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .take(ai::MAX_TRANSLATION_LINES)
            .map(str::to_string)
            .collect()
    }

    fn new() -> (Self, Task<Message>) {
        let discord_state = Arc::new(discord::DiscordState::new());
        let discord_configured = discord::status()["configured"].as_bool().unwrap_or(false);

        let mut app = Self {
            store: None,
            discord_state,
            listenbrainz_state: Arc::new(listenbrainz::ListenBrainzState::new(None)),
            librefm_state: Arc::new(librefm::LibreFmState::new(None)),
            spotify_state: Arc::new(
                spotify::SpotifyState::new(json!({})).expect("empty Spotify session is valid"),
            ),
            together_state: Arc::new(together::TogetherState::new()),

            page: Page::Home,
            show_now_playing: false,
            library_tab: LibraryTab::Local,
            search_tab: SearchTab::Songs,
            settings_tab: SettingsTab::Appearance,
            theme_mode: ThemeMode::Dark,

            tracks: Vec::new(),
            directories: Vec::new(),
            favorites: Vec::new(),
            playlists: Vec::new(),
            selected_playlist_id: None,
            playlist_name: String::new(),
            scanning: false,
            total_listening_seconds: 0.0,

            home_chips: Vec::new(),
            home_mood_params: String::new(),
            home_shelves: Vec::new(),
            home_loading: true,
            active_category: "trending".to_string(),
            category_tracks: Vec::new(),
            category_loading: true,

            search_query: String::new(),
            search_submitted: String::new(),
            search_tracks: Vec::new(),
            search_collections: Vec::new(),
            search_loading: false,
            selected_collection: None,
            collection_tracks: Vec::new(),
            collection_loading: false,

            spotify_connected: false,
            spotify_user_label: None,
            spotify_user_avatar: None,
            spotify_busy: false,
            spotify_refresh_busy: false,
            spotify_refresh_failed: false,
            spotify_tab: SpotifyTab::Liked,
            spotify_liked: Vec::new(),
            spotify_liked_loading: false,
            spotify_liked_loaded: false,
            spotify_playlists: Vec::new(),
            spotify_playlists_loading: false,
            spotify_playlists_loaded: false,
            spotify_selected_playlist: None,
            spotify_playlist_tracks: Vec::new(),
            spotify_playlist_loading: false,
            spotify_error: None,

            youtube_connected: false,
            youtube_cookie_input: String::new(),

            ai_provider: "openai".to_string(),
            ai_model: ai::default_model("openai").to_string(),
            ai_language: "English".to_string(),
            ai_api_key_input: String::new(),
            ai_configured: false,
            lyrics_translating: false,
            translated_lines: Vec::new(),
            show_translated_lyrics: false,
            translated_language: None,

            together_join_input: String::new(),
            together_hosting: false,
            together_host_url: None,
            together_clients: 0,
            together_connected_url: None,
            together_remote_state: None,
            together_status: None,

            backup_status: None,

            podcast_subscriptions: Vec::new(),
            podcast_results: Vec::new(),
            podcast_feed: None,
            podcast_query: String::new(),
            loading_podcasts: false,

            installed_addons: json!({"themes": [], "extensions": []}),

            recap_period: RecapPeriod::Month,
            recap_offset: 0,
            recap_data: Value::Null,

            audio: AudioEngine::default(),
            queue: Vec::new(),
            queue_index: None,
            current_track: None,
            active_play_event_id: None,
            last_recorded_pos: 0.0,
            pending_listen_secs: 0.0,
            current_scrobbled: false,
            lyrics: None,
            lyrics_loading: false,
            sponsor_segments: Vec::new(),
            playback_position: 0.0,
            volume: 0.8,
            is_playing: false,
            pending_stream_id: None,
            stream_loading: false,

            discord_configured,
            discord_rpc_enabled: true,
            discord_presence_active: false,
            listenbrainz_connected: false,
            listenbrainz_username: String::new(),
            listenbrainz_input_token: String::new(),
            listenbrainz_busy: false,
            librefm_connected: false,
            librefm_username: String::new(),
            librefm_input_user: String::new(),
            librefm_input_pass: String::new(),
            librefm_busy: false,
            checking_updates: false,
            update_status: None,
            update_notice: None,

            artwork_cache: HashMap::new(),
            toast: None,
        };

        match Store::open(data_file()) {
            Ok(store) => {
                if let Ok(session) = store.get_listenbrainz_session() {
                    let lb_state = Arc::new(listenbrainz::ListenBrainzState::new(session));
                    if let Ok(status) = lb_state.status() {
                        app.listenbrainz_connected =
                            status["connected"].as_bool().unwrap_or(false);
                        app.listenbrainz_username =
                            status["username"].as_str().unwrap_or_default().to_string();
                    }
                    app.listenbrainz_state = lb_state;
                }
                if let Ok(session) = store.get_librefm_session() {
                    let lfm_state = Arc::new(librefm::LibreFmState::new(session));
                    if let Ok(status) = lfm_state.status() {
                        app.librefm_connected =
                            status["connected"].as_bool().unwrap_or(false);
                        app.librefm_username =
                            status["username"].as_str().unwrap_or_default().to_string();
                    }
                    app.librefm_state = lfm_state;
                }
                let spotify_session = store
                    .get_spotify_session()
                    .unwrap_or_else(|_| json!({}));
                match spotify::SpotifyState::new(spotify_session) {
                    Ok(spotify_state) => {
                        app.spotify_state = Arc::new(spotify_state);
                        app.sync_spotify_status();
                    }
                    Err(error) => app.toast = Some((error, true)),
                }
                if let Ok(Some(cookie)) = store.get_youtube_cookie() {
                    match ytmusic::configure_auth(Some(cookie)) {
                        Ok(status) => {
                            app.youtube_connected =
                                status["connected"].as_bool().unwrap_or(false)
                        }
                        Err(error) => app.toast = Some((error, true)),
                    }
                }
                if let Ok(config) = store.get_ai_config() {
                    app.ai_provider = config["provider"]
                        .as_str()
                        .unwrap_or("openai")
                        .to_string();
                    app.ai_model = config["model"]
                        .as_str()
                        .unwrap_or_else(|| ai::default_model(&app.ai_provider))
                        .to_string();
                    app.ai_language = config["targetLanguage"]
                        .as_str()
                        .unwrap_or("English")
                        .to_string();
                    app.ai_configured = config["configured"].as_bool().unwrap_or(false);
                }
                match store.get_state() {
                    Ok(state) => app.apply_saved_state(&state),
                    Err(error) => app.toast = Some((error, true)),
                }
                app.store = Some(Arc::new(store));
            }
            Err(error) => app.toast = Some((error, true)),
        }

        app.refresh_recap();

        let mut tasks = vec![
            Task::perform(
                async move { ytmusic::home_feed(&Value::String(String::new())).await },
                Message::HomeFeedLoaded,
            ),
            Task::perform(
                async move { ("trending".to_string(), ytmusic::category("trending").await) },
                |(cat, res)| Message::CategoryLoaded(cat, res),
            ),
            Task::perform(async move { updates::check().await }, Message::UpdatesChecked),
        ];

        if !app.directories.is_empty() {
            app.scanning = true;
            let directories = app.directories.clone();
            tasks.push(Task::perform(
                async move { scan_directories(directories) },
                Message::LibraryScanComplete,
            ));
        }

        if app.spotify_connected {
            let load_task = app.spotify_load_library();
            tasks.push(load_task);
            let avatar_task = app.spotify_avatar_task();
            tasks.push(avatar_task);
        }

        (app, Task::batch(tasks))
    }

    fn set_toast(&mut self, msg: impl Into<String>, is_error: bool) {
        self.toast = Some((msg.into(), is_error));
    }

    fn refresh_recap(&mut self) {
        let Some(store) = &self.store else {
            return;
        };
        let (start_ms, end_ms, _) = recap_period_range(self.recap_period, self.recap_offset);
        if let Ok(recap) = store.get_recap(&json!(start_ms), &json!(end_ms)) {
            self.recap_data = recap;
        }
    }

    fn flush_listening_time(&mut self) {
        if let (Some(store), Some(event_id)) = (&self.store, self.active_play_event_id.clone()) {
            if self.pending_listen_secs >= 1.0 {
                let seconds = self.pending_listen_secs as f64;
                self.pending_listen_secs = 0.0;
                if store
                    .record_listening_time(&json!(event_id), &json!(seconds))
                    .is_ok()
                {
                    self.total_listening_seconds += seconds;
                }
            }
        }
    }

    fn discord_sync_task(&mut self) -> Task<Message> {
        if !self.discord_configured {
            return Task::none();
        }
        let state = Arc::clone(&self.discord_state);
        if !self.discord_rpc_enabled || !self.is_playing {
            if !self.discord_presence_active {
                return Task::none();
            }
            self.discord_presence_active = false;
            return Task::perform(
                async move { discord::set_activity(&state, &Value::Null) },
                Message::DiscordResult,
            );
        }
        let Some(track) = &self.current_track else {
            return Task::none();
        };
        self.discord_presence_active = true;
        let payload = json!({
            "title": track.title,
            "artist": track.artist,
            "album": track.album,
            "thumbnail": track.thumbnail,
            "duration": track.duration,
            "position": self.playback_position,
        });
        Task::perform(
            async move { discord::set_activity(&state, &payload) },
            Message::DiscordResult,
        )
    }

    fn queue_artwork_tasks(&mut self, urls: impl IntoIterator<Item = String>) -> Task<Message> {
        let mut tasks = Vec::new();
        for url in urls {
            if !url.starts_with("https://") && !url.starts_with("http://") {
                continue;
            }
            if self.artwork_cache.contains_key(&url) {
                continue;
            }
            self.artwork_cache.insert(url.clone(), ArtworkState::Loading);
            let req_url = url.clone();
            tasks.push(Task::perform(
                async move {
                    let bytes = fetch_artwork_bytes(&req_url).await;
                    (req_url, bytes)
                },
                |(u, b)| Message::ArtworkLoaded(u, b),
            ));
        }
        Task::batch(tasks)
    }

    fn scrobble_current_track(&mut self) -> Task<Message> {
        if self.current_scrobbled || (!self.listenbrainz_connected && !self.librefm_connected) {
            return Task::none();
        }
        let Some(track) = self.current_track.clone() else {
            return Task::none();
        };
        let duration = track.duration.max(0.0);
        let threshold = (duration * 0.5).min(240.0);
        if duration < 30.0 || f64::from(self.playback_position) < threshold {
            return Task::none();
        }
        self.current_scrobbled = true;
        let payload = json!({
            "artist": track.artist,
            "track": track.title,
            "album": track.album,
            "duration": duration,
        });
        let mut tasks = Vec::new();
        if self.listenbrainz_connected {
            let state = Arc::clone(&self.listenbrainz_state);
            let payload = payload.clone();
            tasks.push(Task::perform(
                async move {
                    let _ = listenbrainz::scrobble(&state, &payload).await;
                },
                |_| Message::ClearToast,
            ));
        }
        if self.librefm_connected {
            let state = Arc::clone(&self.librefm_state);
            tasks.push(Task::perform(
                async move {
                    let _ = librefm::scrobble(&state, &payload).await;
                },
                |_| Message::ClearToast,
            ));
        }
        Task::batch(tasks)
    }

    fn start_track(&mut self, track: Track) -> Task<Message> {
        self.pending_stream_id = None;
        self.stream_loading = false;
        if track.path.is_some()
            && track.source != "podcast"
            && track.source != "youtube"
            && track.source != "spotify"
        {
            return self.start_resolved_track(track, None);
        }
        let stream_url = track
            .stream_url
            .clone()
            .or_else(|| track.path.clone().filter(|path| path.starts_with("http")));
        if track.source == "youtube" {
            self.pending_stream_id = Some(track.id.clone());
            self.stream_loading = true;
            self.set_toast(format!("Resolving stream for {}...", track.title), false);
            let resource_dir = resource_dir();
            return Task::perform(
                async move {
                    let result = resolve_youtube_audio(&track.id, &resource_dir).await;
                    (track, result)
                },
                |(track, result)| Message::StreamReady(track, result),
            );
        }
        if track.source == "spotify" {
            let track_value = match serde_json::to_value(&track) {
                Ok(value) => value,
                Err(error) => {
                    self.set_toast(format!("Could not prepare Spotify track: {error}"), true);
                    return Task::none();
                }
            };
            self.pending_stream_id = Some(track.id.clone());
            self.stream_loading = true;
            self.set_toast(
                format!("Resolving {} through YouTube Music...", track.title),
                false,
            );
            let resource_dir = resource_dir();
            return Task::perform(
                async move {
                    let result = match spotify::resolve_track(&track_value, &resource_dir).await {
                        Ok(resolved) => {
                            let video_id = resolved["id"].as_str();
                            fetch_resolved_audio(&resolved, video_id, &resource_dir).await
                        }
                        Err(error) => Err(error),
                    };
                    (track, result)
                },
                |(track, result)| Message::StreamReady(track, result),
            );
        }
        if let Some(url) = stream_url {
            self.pending_stream_id = Some(track.id.clone());
            self.stream_loading = true;
            self.set_toast(format!("Loading stream for {}...", track.title), false);
            return Task::perform(
                async move {
                    let result = fetch_audio_bytes(&url, None).await;
                    (track, result)
                },
                |(track, result)| Message::StreamReady(track, result),
            );
        }
        self.start_resolved_track(track, None)
    }

    fn start_resolved_track(
        &mut self,
        track: Track,
        audio_bytes: Option<Vec<u8>>,
    ) -> Task<Message> {
        let scrobble_task = self.scrobble_current_track();
        self.flush_listening_time();
        let play_result = match audio_bytes {
            Some(bytes) => self.audio.play_bytes(bytes, &track.title),
            None => self.audio.play(&track),
        };
        self.pending_stream_id = None;
        self.stream_loading = false;
        match play_result {
            Ok(()) => {
                self.audio.set_volume(self.volume);
                self.current_track = Some(track.clone());
                self.lyrics = None;
                self.lyrics_loading = true;
                self.reset_translation();
                self.sponsor_segments.clear();
                self.playback_position = 0.0;
                self.last_recorded_pos = 0.0;
                self.pending_listen_secs = 0.0;
                self.current_scrobbled = false;
                self.is_playing = true;
                self.toast = None;
                self.broadcast_together_state();

                if let Some(store) = &self.store {
                    if let Ok(value) = serde_json::to_value(&track) {
                        if let Ok(res) = store.record_play(&value) {
                            self.active_play_event_id =
                                res["playEventId"].as_str().map(str::to_string);
                            self.total_listening_seconds =
                                res["totalListeningSeconds"].as_f64().unwrap_or(self.total_listening_seconds);
                        }
                    }
                }

                let track_id = track.id.clone();
                let title = track.title.clone();
                let artist = track.artist.clone();
                let album = track.album.clone();
                let duration = track.duration;
                let source = track.source.clone();
                let art_task = track
                    .thumbnail
                    .clone()
                    .map(|u| self.queue_artwork_tasks([u]))
                    .unwrap_or_else(Task::none);
                let discord_task = self.discord_sync_task();

                let mut tasks = vec![
                    scrobble_task,
                    art_task,
                    discord_task,
                    Task::perform(
                        async move {
                            let res = lyrics::get(&[
                                Value::String(title),
                                Value::String(artist),
                                json!(duration),
                            ])
                            .await;
                            (track_id, res)
                        },
                        |(id, res)| Message::LyricsLoaded(id, res),
                    ),
                ];

                if source == "youtube" {
                    let vid = track.id.clone();
                    tasks.push(Task::perform(
                        async move {
                            let res = sponsorblock::get_segments(&Value::String(vid.clone())).await;
                            (vid, res)
                        },
                        |(id, res)| Message::SponsorBlockLoaded(id, res),
                    ));
                }

                if self.listenbrainz_connected || self.librefm_connected {
                    let np_payload = json!({
                        "artist": track.artist,
                        "track": track.title,
                        "album": album,
                        "duration": duration,
                    });
                    if self.listenbrainz_connected {
                        let lb = Arc::clone(&self.listenbrainz_state);
                        let payload = np_payload.clone();
                        tasks.push(Task::perform(
                            async move {
                                let _ = listenbrainz::update_now_playing(&lb, &payload).await;
                            },
                            |_| Message::ClearToast,
                        ));
                    }
                    if self.librefm_connected {
                        let lfm = Arc::clone(&self.librefm_state);
                        tasks.push(Task::perform(
                            async move {
                                let _ = librefm::update_now_playing(&lfm, &np_payload).await;
                            },
                            |_| Message::ClearToast,
                        ));
                    }
                }

                Task::batch(tasks)
            }
            Err(error) => {
                self.set_toast(error, true);
                Task::none()
            }
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Navigate(page) => {
                self.page = page;
                self.show_now_playing = false;
                if page == Page::Recap {
                    self.refresh_recap();
                }
                if page == Page::Spotify
                    && self.spotify_connected
                    && !self.spotify_busy
                    && !self.spotify_liked_loading
                    && !self.spotify_playlists_loading
                    && (!self.spotify_liked_loaded || !self.spotify_playlists_loaded)
                {
                    return self.spotify_load_library();
                }
            }
            Message::ToggleNowPlaying => {
                if self.current_track.is_some() {
                    self.show_now_playing = !self.show_now_playing;
                }
            }
            Message::ClearToast => self.toast = None,
            Message::DismissUpdate => self.update_notice = None,

            // Home / YouTube Music
            Message::LoadHomeFeed(mood) => {
                self.home_mood_params = mood.clone();
                self.home_loading = true;
                return Task::perform(
                    async move { ytmusic::home_feed(&Value::String(mood)).await },
                    Message::HomeFeedLoaded,
                );
            }
            Message::HomeFeedLoaded(result) => {
                self.home_loading = false;
                match result {
                    Ok(value) => {
                        self.home_chips = value["chips"]
                            .as_array()
                            .map(|items| {
                                items
                                    .iter()
                                    .filter_map(|c| {
                                        let label = c["label"].as_str()?.to_string();
                                        let params = c["params"].as_str().unwrap_or_default().to_string();
                                        Some((label, params))
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        self.home_shelves = parse_home_shelves(&value["shelves"]);
                        let urls: Vec<String> = self
                            .home_shelves
                            .iter()
                            .flat_map(|s| s.items.iter().map(|i| i.thumbnail.clone()))
                            .take(24)
                            .collect();
                        return self.queue_artwork_tasks(urls);
                    }
                    Err(error) => self.set_toast(format!("Home feed unavailable: {error}"), true),
                }
            }
            Message::SelectCategory(cat) => {
                self.active_category = cat.clone();
                self.category_loading = true;
                return Task::perform(
                    async move { (cat.clone(), ytmusic::category(&cat).await) },
                    |(cat, res)| Message::CategoryLoaded(cat, res),
                );
            }
            Message::CategoryLoaded(cat, result) => {
                if self.active_category != cat {
                    return Task::none();
                }
                self.category_loading = false;
                match result {
                    Ok(items) => {
                        self.category_tracks = items
                            .iter()
                            .filter_map(track_from_yt)
                            .collect();
                        let urls: Vec<String> = self
                            .category_tracks
                            .iter()
                            .filter_map(|t| t.thumbnail.clone())
                            .take(20)
                            .collect();
                        return self.queue_artwork_tasks(urls);
                    }
                    Err(error) => self.set_toast(format!("Could not load category: {error}"), true),
                }
            }
            Message::OpenCollection(origin, item) => {
                self.selected_collection = Some((origin, item.clone()));
                self.collection_tracks.clear();
                self.collection_loading = true;
                let id = item.id;
                let art_task = self.queue_artwork_tasks([item.thumbnail]);
                return Task::batch([
                    art_task,
                    Task::perform(
                        async move { ytmusic::collection_tracks(&Value::String(id)).await },
                        Message::CollectionLoaded,
                    ),
                ]);
            }
            Message::CollectionLoaded(result) => {
                self.collection_loading = false;
                match result {
                    Ok(val) => {
                        self.collection_tracks = val
                            .as_array()
                            .map(|items| items.iter().filter_map(track_from_yt).collect())
                            .unwrap_or_default();
                    }
                    Err(error) => self.set_toast(error, true),
                }
            }
            Message::CloseCollection => {
                self.selected_collection = None;
                self.collection_tracks.clear();
            }

            // Search
            Message::SearchChanged(q) => self.search_query = q,
            Message::SearchTabSelected(tab) => {
                self.search_tab = tab;
                self.selected_collection = None;
                if !self.search_submitted.is_empty() && tab != SearchTab::Local {
                    return self.run_search();
                }
            }
            Message::SubmitSearch => {
                self.selected_collection = None;
                self.search_submitted = self.search_query.trim().to_string();
                if self.search_tab != SearchTab::Local && !self.search_submitted.is_empty() {
                    return self.run_search();
                }
            }
            Message::SearchSongsLoaded(result) => {
                self.search_loading = false;
                match result {
                    Ok(val) => {
                        self.search_tracks = val
                            .as_array()
                            .map(|items| items.iter().filter_map(track_from_yt).collect())
                            .unwrap_or_default();
                        let urls: Vec<String> = self
                            .search_tracks
                            .iter()
                            .filter_map(|t| t.thumbnail.clone())
                            .take(20)
                            .collect();
                        return self.queue_artwork_tasks(urls);
                    }
                    Err(error) => self.set_toast(error, true),
                }
            }
            Message::SearchCollectionsLoaded(result) => {
                self.search_loading = false;
                match result {
                    Ok(val) => {
                        let kind = self.search_tab.yt_kind().unwrap_or("album").to_string();
                        self.search_collections = val
                            .as_array()
                            .map(|items| {
                                items
                                    .iter()
                                    .filter_map(|item| collection_from_value(item, &kind))
                                    .collect()
                            })
                            .unwrap_or_default();
                        let urls: Vec<String> = self
                            .search_collections
                            .iter()
                            .map(|c| c.thumbnail.clone())
                            .take(20)
                            .collect();
                        return self.queue_artwork_tasks(urls);
                    }
                    Err(error) => self.set_toast(error, true),
                }
            }

            // Library & Playlists
            Message::ChooseMusicFolder => {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Choose a music folder")
                    .pick_folder()
                {
                    let directory = path.to_string_lossy().into_owned();
                    if !self.directories.contains(&directory) {
                        self.directories.push(directory.clone());
                        self.persist_directories();
                    }
                    self.scanning = true;
                    return Task::perform(
                        async move { scan_directories(vec![directory]) },
                        Message::LibraryScanComplete,
                    );
                }
            }
            Message::RescanLibrary => {
                if self.directories.is_empty() {
                    self.set_toast("Add a music folder first.", false);
                    return Task::none();
                }
                self.tracks.clear();
                self.scanning = true;
                let dirs = self.directories.clone();
                return Task::perform(
                    async move { scan_directories(dirs) },
                    Message::LibraryScanComplete,
                );
            }
            Message::LibraryScanComplete(outcome) => {
                self.scanning = false;
                let mut known = self
                    .tracks
                    .iter()
                    .map(|track| track.id.clone())
                    .collect::<HashSet<_>>();
                self.tracks.extend(
                    outcome
                        .tracks
                        .into_iter()
                        .filter(|track| known.insert(track.id.clone())),
                );
                self.tracks.sort_by(|left, right| {
                    left.title.to_lowercase().cmp(&right.title.to_lowercase())
                });
                if outcome.errors.is_empty() {
                    self.set_toast(format!("Library ready · {} local tracks.", self.tracks.len()), false);
                } else {
                    self.set_toast(format!("Scan warnings: {}", outcome.errors.join("; ")), true);
                }
            }
            Message::ToggleFavorite(track) => {
                if let Some(store) = &self.store {
                    match serde_json::to_value(&track)
                        .map_err(|error| error.to_string())
                        .and_then(|value| store.toggle_favorite(&value))
                        .and_then(|value| decode_array(value, "favorites"))
                    {
                        Ok(favorites) => {
                            self.favorites = favorites;
                        }
                        Err(error) => self.set_toast(error, true),
                    }
                }
            }
            Message::LibraryTabSelected(tab) => {
                self.library_tab = tab;
                if tab != LibraryTab::Playlists {
                    self.selected_playlist_id = None;
                }
            }
            Message::PlaylistNameChanged(name) => self.playlist_name = name,
            Message::CreatePlaylist => {
                let name = self.playlist_name.trim().to_string();
                if name.is_empty() {
                    self.set_toast("Enter a playlist name.", true);
                } else if let Some(store) = &self.store {
                    match store
                        .create_playlist(&json!(name))
                        .and_then(|value| decode_array(value, "playlists"))
                    {
                        Ok(playlists) => {
                            self.playlists = playlists;
                            self.playlist_name.clear();
                            self.set_toast(format!("Created playlist “{name}”."), false);
                        }
                        Err(error) => self.set_toast(error, true),
                    }
                }
            }
            Message::DeletePlaylist(id) => {
                if let Some(store) = &self.store {
                    match store
                        .delete_playlist(&json!(id))
                        .and_then(|value| decode_array(value, "playlists"))
                    {
                        Ok(playlists) => {
                            self.playlists = playlists;
                            if self.selected_playlist_id.as_deref() == Some(id.as_str()) {
                                self.selected_playlist_id = None;
                            }
                            self.set_toast("Playlist deleted.", false);
                        }
                        Err(error) => self.set_toast(error, true),
                    }
                }
            }
            Message::OpenPlaylist(id) => self.selected_playlist_id = id,
            Message::AddCurrentToPlaylist(playlist_id) => {
                let Some(track) = self.current_track.clone() else {
                    self.set_toast("Play a track first to add it to a playlist.", false);
                    return Task::none();
                };
                if let Some(store) = &self.store {
                    match serde_json::to_value(&track)
                        .map_err(|e| e.to_string())
                        .and_then(|v| store.add_track_to_playlist(&json!(playlist_id), &v))
                        .and_then(|v| decode_array(v, "playlists"))
                    {
                        Ok(playlists) => {
                            self.playlists = playlists;
                            self.set_toast(format!("Added “{}” to playlist.", track.title), false);
                        }
                        Err(error) => self.set_toast(error, true),
                    }
                }
            }
            Message::RemoveTrackFromPlaylist(playlist_id, track_id) => {
                if let Some(store) = &self.store {
                    match store
                        .remove_track_from_playlist(&json!(playlist_id), &json!(track_id))
                        .and_then(|v| decode_array(v, "playlists"))
                    {
                        Ok(playlists) => self.playlists = playlists,
                        Err(error) => self.set_toast(error, true),
                    }
                }
            }
            Message::ImportM3u => {
                let Some(path) = rfd::FileDialog::new()
                    .set_title("Import M3U playlist")
                    .add_filter("M3U Playlist", &["m3u8", "m3u"])
                    .pick_file()
                else {
                    return Task::none();
                };
                let Some(store) = self.store.clone() else {
                    return Task::none();
                };
                match store.import_m3u(&path).and_then(|payload| {
                    decode_array(payload["playlists"].clone(), "playlists")
                        .map(|playlists| (payload, playlists))
                }) {
                    Ok((payload, playlists)) => {
                        self.playlists = playlists;
                        self.library_tab = LibraryTab::Playlists;
                        self.selected_playlist_id = None;
                        let count = payload["importedCount"].as_u64().unwrap_or(0);
                        let name = payload["name"].as_str().unwrap_or("playlist");
                        self.set_toast(
                            format!("Imported {count} tracks into \"{name}\"."),
                            false,
                        );
                    }
                    Err(error) => self.set_toast(error, true),
                }
            }
            Message::ExportM3u(playlist_id) => {
                let Some(store) = self.store.clone() else {
                    return Task::none();
                };
                let name = self
                    .playlists
                    .iter()
                    .find(|playlist| playlist.id == playlist_id)
                    .map(|playlist| playlist.name.clone())
                    .unwrap_or_else(|| "playlist".to_string());
                let safe_name: String = name
                    .chars()
                    .map(|character| {
                        if matches!(character, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
                        {
                            '_'
                        } else {
                            character
                        }
                    })
                    .collect();
                let Some(path) = rfd::FileDialog::new()
                    .set_title("Export M3U playlist")
                    .set_file_name(format!("{safe_name}.m3u8"))
                    .add_filter("M3U Playlist", &["m3u8", "m3u"])
                    .save_file()
                else {
                    return Task::none();
                };
                match store
                    .export_m3u(&json!(playlist_id))
                    .and_then(|contents| {
                        std::fs::write(&path, contents)
                            .map_err(|error| format!("Could not write M3U file: {error}"))
                    }) {
                    Ok(()) => self.set_toast(
                        format!("Exported playlist to {}.", path.display()),
                        false,
                    ),
                    Err(error) => self.set_toast(error, true),
                }
            }

            // Podcasts
            Message::PodcastSearchChanged(q) => self.podcast_query = q,
            Message::PodcastSearch => {
                let query = self.podcast_query.trim().to_string();
                if query.is_empty() {
                    self.set_toast("Enter a podcast name or RSS feed URL.", true);
                    return Task::none();
                }
                self.loading_podcasts = true;
                if query.starts_with("http://") || query.starts_with("https://") {
                    return Task::perform(
                        async move { podcasts::get_feed(&Value::String(query)).await },
                        Message::PodcastFeedComplete,
                    );
                }
                return Task::perform(
                    async move { podcasts::search(&Value::String(query)).await },
                    Message::PodcastSearchComplete,
                );
            }
            Message::PodcastSearchComplete(result) => {
                self.loading_podcasts = false;
                match result {
                    Ok(results) => {
                        self.podcast_results = results.as_array().cloned().unwrap_or_default();
                        self.podcast_feed = None;
                        let urls: Vec<String> = self
                            .podcast_results
                            .iter()
                            .filter_map(|s| s["artwork"].as_str().map(str::to_string))
                            .take(20)
                            .collect();
                        return self.queue_artwork_tasks(urls);
                    }
                    Err(error) => self.set_toast(error, true),
                }
            }
            Message::OpenPodcastFeed(feed_url) => {
                self.loading_podcasts = true;
                return Task::perform(
                    async move { podcasts::get_feed(&Value::String(feed_url)).await },
                    Message::PodcastFeedComplete,
                );
            }
            Message::PodcastFeedComplete(result) => {
                self.loading_podcasts = false;
                match result {
                    Ok(feed) => self.podcast_feed = Some(feed),
                    Err(error) => self.set_toast(error, true),
                }
            }
            Message::ClosePodcastFeed => self.podcast_feed = None,
            Message::SubscribePodcast(show) => {
                if let Some(store) = &self.store {
                    match store.update_podcast_subscription(&show, true) {
                        Ok(subscriptions) => {
                            self.podcast_subscriptions =
                                subscriptions.as_array().cloned().unwrap_or_default();
                            self.set_toast("Subscribed to podcast.", false);
                        }
                        Err(error) => self.set_toast(error, true),
                    }
                }
            }
            Message::UnsubscribePodcast(feed_url) => {
                if let Some(store) = &self.store {
                    match store.update_podcast_subscription(&json!(feed_url), false) {
                        Ok(subscriptions) => {
                            self.podcast_subscriptions =
                                subscriptions.as_array().cloned().unwrap_or_default();
                            self.set_toast("Unsubscribed from podcast.", false);
                        }
                        Err(error) => self.set_toast(error, true),
                    }
                }
            }

            // Marketplace & Theme
            Message::ApplyTheme(mode) => {
                self.theme_mode = ThemeMode::from_str(&mode);
                if let Some(store) = &self.store {
                    if let Err(error) = store.save_preferences(&json!({"theme": self.theme_mode.as_str()})) {
                        self.set_toast(error, true);
                    }
                }
            }
            Message::ToggleAddon(id, kind) => {
                let installed = self.installed_addons[if kind == "theme" {
                    "themes"
                } else {
                    "extensions"
                }]
                .as_array()
                .is_some_and(|items| items.iter().any(|item| item.as_str() == Some(&id)));
                if let Some(store) = &self.store {
                    match store.set_addon_installed(&id, &kind, !installed) {
                        Ok(addons) => self.installed_addons = addons,
                        Err(error) => self.set_toast(error, true),
                    }
                }
            }

            // Playback & Queue
            Message::PlayTrack(track) => {
                self.queue = vec![track.clone()];
                self.queue_index = Some(0);
                return self.start_track(track);
            }
            Message::PlayFromList(list, index) => {
                if let Some(track) = list.get(index).cloned() {
                    self.queue = list;
                    self.queue_index = Some(index);
                    return self.start_track(track);
                }
            }
            Message::ShuffleList(mut list) => {
                if list.is_empty() {
                    return Task::none();
                }
                let nanos = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|duration| duration.as_nanos() as u64)
                    .unwrap_or(0x9E37_79B9_7F4A_7C15);
                let mut state = (nanos ^ (list.len() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)) | 1;
                for i in (1..list.len()).rev() {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    let j = (state as usize) % (i + 1);
                    list.swap(i, j);
                }
                let first = list[0].clone();
                self.queue = list;
                self.queue_index = Some(0);
                return self.start_track(first);
            }
            Message::TogglePlayback => match self.audio.toggle() {
                Ok(playing) => {
                    self.is_playing = playing;
                    if !playing {
                        self.flush_listening_time();
                    }
                    self.broadcast_together_state();
                    return self.discord_sync_task();
                }
                Err(error) => self.set_toast(error, true),
            },
            Message::SkipNext => {
                if let Some(idx) = self.queue_index {
                    if idx + 1 < self.queue.len() {
                        let next = self.queue[idx + 1].clone();
                        self.queue_index = Some(idx + 1);
                        return self.start_track(next);
                    }
                }
            }
            Message::SkipPrev => {
                if self.playback_position > 4.0 {
                    if self.audio.seek(0.0).is_ok() {
                        self.playback_position = 0.0;
                        self.broadcast_together_state();
                        return self.discord_sync_task();
                    }
                } else if let Some(idx) = self.queue_index {
                    if idx > 0 {
                        let prev = self.queue[idx - 1].clone();
                        self.queue_index = Some(idx - 1);
                        return self.start_track(prev);
                    }
                }
            }
            Message::SeekChanged(seconds) => match self.audio.seek(seconds) {
                Ok(()) => {
                    self.playback_position = seconds;
                    self.last_recorded_pos = seconds;
                    self.broadcast_together_state();
                    return self.discord_sync_task();
                }
                Err(error) => self.set_toast(error, true),
            },
            Message::VolumeChanged(volume) => {
                self.volume = volume.clamp(0.0, 1.0);
                self.audio.set_volume(self.volume);
                if let Some(store) = &self.store {
                    let _ = store.save_preferences(&json!({"volume": self.volume}));
                }
            }
            Message::LyricsLoaded(track_id, result) => {
                if self.current_track.as_ref().map(|t| t.id.as_str()) == Some(track_id.as_str()) {
                    self.lyrics_loading = false;
                    if let Ok(lyrics) = result {
                        self.lyrics = Some(lyrics);
                    }
                }
            }
            Message::StreamReady(track, result) => {
                if self.pending_stream_id.as_deref() != Some(track.id.as_str()) {
                    return Task::none();
                }
                self.pending_stream_id = None;
                self.stream_loading = false;
                match result {
                    Ok(bytes) => return self.start_resolved_track(track, Some(bytes)),
                    Err(error) => self.set_toast(error, true),
                }
            }
            Message::SponsorBlockLoaded(video_id, result) => {
                if self.current_track.as_ref().map(|t| t.id.as_str()) == Some(video_id.as_str()) {
                    if let Ok(val) = result {
                        self.sponsor_segments = val
                            .as_array()
                            .map(|items| {
                                items
                                    .iter()
                                    .filter_map(|s| {
                                        Some((
                                            s["start"].as_f64()?,
                                            s["end"].as_f64()?,
                                            s["category"].as_str().unwrap_or("sponsor").to_string(),
                                        ))
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                    }
                }
            }
            Message::PlaybackTick => {
                let pos = self.audio.position();
                let playing = self.audio.is_playing();
                if playing && pos > self.last_recorded_pos {
                    let delta = (pos - self.last_recorded_pos).min(2.0);
                    self.pending_listen_secs += delta;
                    if self.pending_listen_secs >= 10.0 {
                        self.flush_listening_time();
                    }
                }
                self.last_recorded_pos = pos;
                self.playback_position = pos;
                self.is_playing = playing;

                if self.audio.is_finished() {
                    self.flush_listening_time();
                    let scrobble_task = self.scrobble_current_track();
                    if let Some(idx) = self.queue_index {
                        if idx + 1 < self.queue.len() {
                            let next = self.queue[idx + 1].clone();
                            self.queue_index = Some(idx + 1);
                            let next_task = self.start_track(next);
                            return Task::batch(vec![scrobble_task, next_task]);
                        }
                    }
                    return scrobble_task;
                }
            }

            // Recap
            Message::RecapPeriodChanged(period) => {
                self.recap_period = period;
                self.recap_offset = 0;
                self.refresh_recap();
            }
            Message::RecapShift(delta) => {
                self.recap_offset = (self.recap_offset + delta).min(0);
                self.refresh_recap();
            }

            // Settings & Integrations
            Message::SettingsTabSelected(tab) => self.settings_tab = tab,
            Message::ToggleDiscordRpc => {
                self.discord_rpc_enabled = !self.discord_rpc_enabled;
                if let Some(store) = &self.store {
                    let _ = store.save_preferences(
                        &json!({"discordRpcEnabled": self.discord_rpc_enabled}),
                    );
                }
                return self.discord_sync_task();
            }
            Message::DiscordResult(res) => {
                if let Err(err) = res {
                    self.discord_presence_active = false;
                    self.set_toast(format!("Discord RPC: {err}"), true);
                }
            }
            Message::ListenBrainzTokenChanged(token) => self.listenbrainz_input_token = token,
            Message::ListenBrainzConnect => {
                let Some(store) = self.store.clone() else {
                    return Task::none();
                };
                let lb = Arc::clone(&self.listenbrainz_state);
                let token = self.listenbrainz_input_token.trim().to_string();
                if token.is_empty() {
                    self.set_toast("Enter your ListenBrainz user token.", true);
                    return Task::none();
                }
                self.listenbrainz_busy = true;
                return Task::perform(
                    async move { listenbrainz::connect(&lb, &store, &Value::String(token)).await },
                    Message::ListenBrainzConnectResult,
                );
            }
            Message::ListenBrainzConnectResult(res) => {
                self.listenbrainz_busy = false;
                match res {
                    Ok(payload) => {
                        self.listenbrainz_connected =
                            payload["connected"].as_bool().unwrap_or(false);
                        self.listenbrainz_username =
                            payload["username"].as_str().unwrap_or_default().to_string();
                        self.listenbrainz_input_token.clear();
                        self.set_toast(
                            format!(
                                "Connected to ListenBrainz as {}.",
                                self.listenbrainz_username
                            ),
                            false,
                        );
                    }
                    Err(err) => self.set_toast(err, true),
                }
            }
            Message::ListenBrainzLogout => {
                if let Some(store) = &self.store {
                    if let Err(err) = listenbrainz::logout(&self.listenbrainz_state, store) {
                        self.set_toast(err, true);
                    } else {
                        self.listenbrainz_connected = false;
                        self.listenbrainz_username.clear();
                        self.set_toast("Disconnected from ListenBrainz.", false);
                    }
                }
            }
            Message::LibreFmUserChanged(user) => self.librefm_input_user = user,
            Message::LibreFmPassChanged(pass) => self.librefm_input_pass = pass,
            Message::LibreFmConnect => {
                let Some(store) = self.store.clone() else {
                    return Task::none();
                };
                let lfm = Arc::clone(&self.librefm_state);
                let user = self.librefm_input_user.trim().to_string();
                let pass = self.librefm_input_pass.clone();
                if user.is_empty() || pass.is_empty() {
                    self.set_toast("Enter your Libre.fm username and password.", true);
                    return Task::none();
                }
                self.librefm_busy = true;
                return Task::perform(
                    async move {
                        librefm::connect(&lfm, &store, &Value::String(user), &Value::String(pass))
                            .await
                    },
                    Message::LibreFmConnectResult,
                );
            }
            Message::LibreFmConnectResult(res) => {
                self.librefm_busy = false;
                match res {
                    Ok(payload) => {
                        self.librefm_connected = payload["connected"].as_bool().unwrap_or(false);
                        self.librefm_username =
                            payload["username"].as_str().unwrap_or_default().to_string();
                        self.librefm_input_pass.clear();
                        self.set_toast(
                            format!("Connected to Libre.fm as {}.", self.librefm_username),
                            false,
                        );
                    }
                    Err(err) => self.set_toast(err, true),
                }
            }
            Message::LibreFmLogout => {
                if let Some(store) = &self.store {
                    if let Err(err) = librefm::logout(&self.librefm_state, store) {
                        self.set_toast(err, true);
                    } else {
                        self.librefm_connected = false;
                        self.librefm_username.clear();
                        self.set_toast("Disconnected from Libre.fm.", false);
                    }
                }
            }
            Message::SpotifyConnect => {
                if self.spotify_busy {
                    return Task::none();
                }
                let Some(store) = self.store.clone() else {
                    return Task::none();
                };
                let state = Arc::clone(&self.spotify_state);
                self.spotify_busy = true;
                self.spotify_error = None;
                self.set_toast(
                    "Opening Spotify sign-in. Sign in and open your library to capture the web-player token.",
                    false,
                );
                return Task::perform(
                    async move { spotify::connect(&state, &store).await },
                    Message::SpotifyAuthResult,
                );
            }
            Message::SpotifyAuthResult(result) => {
                self.spotify_busy = false;
                match result {
                    Ok(_) => {
                        self.sync_spotify_status();
                        self.spotify_connected = true;
                        self.spotify_error = None;
                        self.spotify_refresh_failed = false;
                        self.spotify_tab = SpotifyTab::Liked;
                        self.spotify_liked.clear();
                        self.spotify_liked_loaded = false;
                        self.spotify_playlists.clear();
                        self.spotify_playlists_loaded = false;
                        self.spotify_selected_playlist = None;
                        self.spotify_playlist_tracks.clear();
                        let label = self
                            .spotify_user_label
                            .clone()
                            .unwrap_or_else(|| "Spotify User".to_string());
                        self.set_toast(format!("Connected to Spotify as {label}."), false);
                        let load_task = self.spotify_load_library();
                        let avatar_task = self.spotify_avatar_task();
                        return Task::batch(vec![load_task, avatar_task]);
                    }
                    Err(err) => {
                        self.sync_spotify_status();
                        self.spotify_error = Some(err.clone());
                        self.set_toast(err, true);
                    }
                }
            }
            Message::SpotifyDisconnect => {
                if self.spotify_busy {
                    return Task::none();
                }
                let Some(store) = self.store.clone() else {
                    return Task::none();
                };
                let state = Arc::clone(&self.spotify_state);
                self.spotify_busy = true;
                return Task::perform(
                    async move { spotify::disconnect(&state, &store).await },
                    Message::SpotifyDisconnectResult,
                );
            }
            Message::SpotifyDisconnectResult(result) => {
                self.spotify_busy = false;
                match result {
                    Ok(_) => {
                        self.spotify_connected = false;
                        self.spotify_user_label = None;
                        self.spotify_user_avatar = None;
                        self.spotify_refresh_busy = false;
                        self.spotify_refresh_failed = false;
                        self.spotify_liked.clear();
                        self.spotify_liked_loading = false;
                        self.spotify_liked_loaded = false;
                        self.spotify_playlists.clear();
                        self.spotify_playlists_loading = false;
                        self.spotify_playlists_loaded = false;
                        self.spotify_selected_playlist = None;
                        self.spotify_playlist_tracks.clear();
                        self.spotify_playlist_loading = false;
                        self.spotify_error = None;
                        self.spotify_tab = SpotifyTab::Liked;
                        self.set_toast("Disconnected from Spotify.", false);
                    }
                    Err(err) => self.set_toast(err, true),
                }
            }
            Message::SpotifyTabSelected(tab) => self.spotify_tab = tab,
            Message::SpotifyReloadLibrary => return self.spotify_load_library(),
            Message::SpotifyLikedLoaded(result) => {
                self.spotify_liked_loading = false;
                if !self.spotify_connected {
                    return Task::none();
                }
                match result
                    .and_then(|value| decode_array::<Track>(value, "Spotify liked songs"))
                {
                    Ok(tracks) => {
                        self.spotify_liked = tracks;
                        self.spotify_liked_loaded = true;
                        let urls: Vec<String> = self
                            .spotify_liked
                            .iter()
                            .filter_map(|track| track.thumbnail.clone())
                            .take(80)
                            .collect();
                        return self.queue_artwork_tasks(urls);
                    }
                    Err(err) => {
                        self.spotify_error = Some(err.clone());
                        self.set_toast(err, true);
                    }
                }
            }
            Message::SpotifyPlaylistsLoaded(result) => {
                self.spotify_playlists_loading = false;
                if !self.spotify_connected {
                    return Task::none();
                }
                match result
                    .and_then(|value| decode_array::<SpotifyPlaylist>(value, "Spotify playlists"))
                {
                    Ok(playlists) => {
                        self.spotify_playlists = playlists;
                        self.spotify_playlists_loaded = true;
                        let urls: Vec<String> = self
                            .spotify_playlists
                            .iter()
                            .filter_map(|playlist| playlist.thumbnail.clone())
                            .take(80)
                            .collect();
                        return self.queue_artwork_tasks(urls);
                    }
                    Err(err) => {
                        self.spotify_error = Some(err.clone());
                        self.set_toast(err, true);
                    }
                }
            }
            Message::SpotifyOpenPlaylist(playlist) => {
                let Some(store) = self.store.clone() else {
                    return Task::none();
                };
                let state = Arc::clone(&self.spotify_state);
                let playlist_id = playlist.id.clone();
                let message_id = playlist_id.clone();
                self.spotify_tab = SpotifyTab::Playlists;
                self.spotify_selected_playlist = Some(playlist);
                self.spotify_playlist_tracks.clear();
                self.spotify_playlist_loading = true;
                return Task::perform(
                    async move {
                        let value = Value::String(playlist_id);
                        let result = spotify::playlist_tracks(&state, &store, &value).await;
                        (message_id, result)
                    },
                    |(id, result)| Message::SpotifyPlaylistTracksLoaded(id, result),
                );
            }
            Message::SpotifyBackToPlaylists => {
                self.spotify_selected_playlist = None;
                self.spotify_playlist_tracks.clear();
                self.spotify_playlist_loading = false;
            }
            Message::SpotifyPlaylistTracksLoaded(id, result) => {
                if self
                    .spotify_selected_playlist
                    .as_ref()
                    .map(|playlist| playlist.id.as_str())
                    != Some(id.as_str())
                {
                    return Task::none();
                }
                self.spotify_playlist_loading = false;
                if !self.spotify_connected {
                    return Task::none();
                }
                match result
                    .and_then(|value| decode_array::<Track>(value, "Spotify playlist tracks"))
                {
                    Ok(tracks) => {
                        self.spotify_playlist_tracks = tracks;
                        let urls: Vec<String> = self
                            .spotify_playlist_tracks
                            .iter()
                            .filter_map(|track| track.thumbnail.clone())
                            .take(120)
                            .collect();
                        return self.queue_artwork_tasks(urls);
                    }
                    Err(err) => {
                        self.spotify_error = Some(err.clone());
                        self.set_toast(err, true);
                    }
                }
            }
            Message::SpotifyRefreshTick => {
                if !self.spotify_connected
                    || self.spotify_busy
                    || self.spotify_refresh_busy
                    || self.spotify_refresh_failed
                {
                    return Task::none();
                }
                if !self.spotify_state.token_needs_refresh().unwrap_or(false) {
                    return Task::none();
                }
                let Some(store) = self.store.clone() else {
                    return Task::none();
                };
                let state = Arc::clone(&self.spotify_state);
                self.spotify_refresh_busy = true;
                return Task::perform(
                    async move { spotify::refresh_if_needed(&state, &store).await },
                    Message::SpotifyRefreshResult,
                );
            }
            Message::SpotifyRefreshResult(result) => {
                self.spotify_refresh_busy = false;
                if !self.spotify_connected {
                    return Task::none();
                }
                match result {
                    Ok(_) => {
                        self.spotify_refresh_failed = false;
                        self.sync_spotify_status();
                        return self.spotify_avatar_task();
                    }
                    Err(err) => {
                        self.spotify_refresh_failed = true;
                        self.set_toast(format!("Spotify session refresh failed: {err}"), true);
                    }
                }
            }

            // YouTube Music account
            Message::YouTubeCookieChanged(cookie) => self.youtube_cookie_input = cookie,
            Message::YouTubeConnect => {
                let cookie = self.youtube_cookie_input.trim().to_string();
                if cookie.is_empty() {
                    self.set_toast("Paste a YouTube Music cookie header or SAPISID first.", true);
                    return Task::none();
                }
                match ytmusic::configure_auth(Some(cookie.clone())) {
                    Ok(status) => {
                        if let Some(store) = &self.store {
                            if let Err(error) = store.save_youtube_cookie(Some(&cookie)) {
                                self.set_toast(error, true);
                                return Task::none();
                            }
                        }
                        self.youtube_connected =
                            status["connected"].as_bool().unwrap_or(false);
                        self.youtube_cookie_input.clear();
                        self.set_toast(
                            "Connected YouTube Music. Personalized feeds now use your session.",
                            false,
                        );
                    }
                    Err(error) => self.set_toast(error, true),
                }
            }
            Message::YouTubeDisconnect => {
                if let Err(error) = ytmusic::configure_auth(None) {
                    self.set_toast(error, true);
                } else {
                    if let Some(store) = &self.store {
                        let _ = store.save_youtube_cookie(None);
                    }
                    self.youtube_connected = false;
                    self.youtube_cookie_input.clear();
                    self.set_toast("Signed out of YouTube Music.", false);
                }
            }

            // AI lyrics translation
            Message::AiProviderSelected(provider) => {
                self.ai_provider = ai::normalize_provider(Some(&provider)).to_string();
                self.ai_model = ai::default_model(&self.ai_provider).to_string();
            }
            Message::AiModelChanged(model) => self.ai_model = model,
            Message::AiLanguageChanged(language) => self.ai_language = language,
            Message::AiApiKeyChanged(key) => self.ai_api_key_input = key,
            Message::AiSaveConfig => {
                let Some(store) = self.store.clone() else {
                    return Task::none();
                };
                let input = json!({
                    "provider": self.ai_provider,
                    "apiKey": self.ai_api_key_input,
                    "model": self.ai_model,
                    "targetLanguage": self.ai_language
                });
                match store.save_ai_config(&input) {
                    Ok(config) => {
                        self.ai_provider = config["provider"]
                            .as_str()
                            .unwrap_or("openai")
                            .to_string();
                        self.ai_model = config["model"].as_str().unwrap_or_default().to_string();
                        self.ai_language = config["targetLanguage"]
                            .as_str()
                            .unwrap_or("English")
                            .to_string();
                        self.ai_configured = config["configured"].as_bool().unwrap_or(false);
                        self.ai_api_key_input.clear();
                        self.set_toast(
                            if self.ai_configured {
                                "AI lyrics translation settings saved."
                            } else {
                                "AI settings saved. Add an API key to enable translation."
                            },
                            false,
                        );
                    }
                    Err(error) => self.set_toast(error, true),
                }
            }
            Message::TranslateLyrics => {
                if self.lyrics_translating {
                    return Task::none();
                }
                let lines = self.current_lyrics_lines();
                if lines.is_empty() {
                    self.set_toast("No lyrics are available to translate yet.", true);
                    return Task::none();
                }
                let Some(store) = self.store.clone() else {
                    return Task::none();
                };
                let config = match store.get_ai_config() {
                    Ok(config) => config,
                    Err(error) => {
                        self.set_toast(error, true);
                        return Task::none();
                    }
                };
                if !config["configured"].as_bool().unwrap_or(false) {
                    self.set_toast("Configure an AI API key in Settings first.", true);
                    return Task::none();
                }
                self.lyrics_translating = true;
                return Task::perform(
                    async move { ai::translate_lyrics(&config, &lines, None).await },
                    Message::LyricsTranslated,
                );
            }
            Message::LyricsTranslated(result) => {
                self.lyrics_translating = false;
                match result {
                    Ok(payload) => {
                        let translated: Vec<String> = payload["translated"]
                            .as_array()
                            .map(|lines| {
                                lines
                                    .iter()
                                    .map(|line| line.as_str().unwrap_or_default().to_string())
                                    .collect()
                            })
                            .unwrap_or_default();
                        if translated.is_empty() {
                            self.set_toast("The AI provider returned no translation.", true);
                        } else {
                            self.translated_language = payload["language"]
                                .as_str()
                                .map(str::to_string);
                            self.translated_lines = translated;
                            self.show_translated_lyrics = true;
                            let language = self
                                .translated_language
                                .clone()
                                .unwrap_or_else(|| "target language".to_string());
                            self.set_toast(format!("Lyrics translated into {language}."), false);
                        }
                    }
                    Err(error) => self.set_toast(error, true),
                }
            }
            Message::ToggleTranslatedLyrics => {
                if !self.translated_lines.is_empty() {
                    self.show_translated_lyrics = !self.show_translated_lyrics;
                }
            }

            // Together Mode
            Message::TogetherJoinChanged(input) => self.together_join_input = input,
            Message::TogetherHost => match self.together_state.start_host(47820) {
                Ok(payload) => {
                    let url = payload["url"].as_str().unwrap_or("ws://127.0.0.1:47820");
                    self.together_status = Some(format!("Hosting Together Mode at {url}."));
                    self.sync_together_status();
                    self.broadcast_together_state();
                    self.set_toast(format!("Together Mode room ready at {url}."), false);
                }
                Err(error) => {
                    self.together_status = Some(error.clone());
                    self.set_toast(error, true);
                }
            },
            Message::TogetherStopHost => {
                self.together_state.stop_host();
                self.together_hosting = false;
                self.together_host_url = None;
                self.together_clients = 0;
                self.together_status = Some("Stopped hosting Together Mode room.".to_string());
                self.set_toast("Stopped hosting Together Mode room.", false);
            }
            Message::TogetherJoin => {
                let input = self.together_join_input.trim().to_string();
                if input.is_empty() {
                    self.set_toast("Enter a Together Mode address first.", true);
                    return Task::none();
                }
                match self.together_state.join(&input) {
                    Ok(_) => {
                        self.together_status = Some(format!("Connected to room at {input}."));
                        self.sync_together_status();
                        self.set_toast(format!("Joined Together Mode room at {input}."), false);
                    }
                    Err(error) => {
                        self.together_status = Some(error.clone());
                        self.set_toast(error, true);
                    }
                }
            }
            Message::TogetherLeave => {
                self.together_state.leave();
                self.together_connected_url = None;
                self.together_remote_state = None;
                self.together_status = Some("Left Together Mode room.".to_string());
                self.set_toast("Left Together Mode room.", false);
            }
            Message::TogetherTick => {
                if self.together_hosting {
                    self.broadcast_together_state();
                }
                let was_connected = self.together_connected_url.is_some();
                self.sync_together_status();
                if was_connected && self.together_connected_url.is_none() && self.together_status.is_none() {
                    self.together_status = Some("Together Mode host disconnected.".to_string());
                }
            }

            // Backups
            Message::ExportBackup => {
                let Some(store) = self.store.clone() else {
                    return Task::none();
                };
                let Some(path) = rfd::FileDialog::new()
                    .set_title("Export TuneRust backup")
                    .set_file_name("tunerust-backup.json")
                    .add_filter("TuneRust Backup", &["json"])
                    .save_file()
                else {
                    return Task::none();
                };
                match store
                    .export_backup()
                    .and_then(|payload| {
                        serde_json::to_vec_pretty(&payload)
                            .map_err(|error| format!("Could not encode backup: {error}"))
                    })
                    .and_then(|contents| {
                        std::fs::write(&path, contents)
                            .map_err(|error| format!("Could not write backup file: {error}"))
                    }) {
                    Ok(()) => {
                        let status = format!("Exported backup to {}.", path.display());
                        self.backup_status = Some(status.clone());
                        self.set_toast(status, false);
                    }
                    Err(error) => {
                        self.backup_status = Some(error.clone());
                        self.set_toast(error, true);
                    }
                }
            }
            Message::ImportBackup => {
                let Some(store) = self.store.clone() else {
                    return Task::none();
                };
                let Some(path) = rfd::FileDialog::new()
                    .set_title("Import TuneRust backup")
                    .add_filter("TuneRust Backup", &["json"])
                    .pick_file()
                else {
                    return Task::none();
                };
                let result = std::fs::read_to_string(&path)
                    .map_err(|error| format!("Could not read backup file: {error}"))
                    .and_then(|contents| {
                        serde_json::from_str::<Value>(&contents)
                            .map_err(|error| format!("Backup file is not valid JSON: {error}"))
                    })
                    .and_then(|payload| store.import_backup(&payload));
                match result {
                    Ok(summary) => {
                        self.reload_store_state();
                        let status = format!(
                            "Restored {} favorites, {} playlists, and {} podcasts.",
                            summary["favorites"].as_u64().unwrap_or(0),
                            summary["playlists"].as_u64().unwrap_or(0),
                            summary["podcasts"].as_u64().unwrap_or(0)
                        );
                        self.backup_status = Some(status.clone());
                        self.set_toast(status, false);
                    }
                    Err(error) => {
                        self.backup_status = Some(error.clone());
                        self.set_toast(error, true);
                    }
                }
            }
            Message::CheckUpdates => {
                self.checking_updates = true;
                self.update_status = None;
                return Task::perform(async move { updates::check().await }, Message::UpdatesChecked);
            }
            Message::UpdatesChecked(res) => {
                self.checking_updates = false;
                match res {
                    Ok(val) => {
                        if val["hasUpdate"].as_bool().unwrap_or(false) {
                            let ver = val["latestVersion"].as_str().unwrap_or_default().to_string();
                            let url = val["url"].as_str().unwrap_or_default().to_string();
                            self.update_status = Some(format!("TuneRust v{ver} is available."));
                            if !ver.is_empty() && !url.is_empty() {
                                self.update_notice = Some(UpdateNotice { version: ver, url });
                            }
                        } else {
                            self.update_status = Some("You are running the latest version.".to_string());
                        }
                    }
                    Err(err) => self.update_status = Some(format!("Update check failed: {err}")),
                }
            }
            Message::OpenUrl(url) => {
                let _ = open_url(&url);
            }

            // Artwork
            Message::ArtworkLoaded(url, bytes) => {
                let state = match bytes {
                    Some(data) => ArtworkState::Loaded(image::Handle::from_bytes(data)),
                    None => ArtworkState::Failed,
                };
                self.artwork_cache.insert(url, state);
            }
        }
        Task::none()
    }

    fn run_search(&mut self) -> Task<Message> {
        let q = self.search_submitted.clone();
        self.search_loading = true;
        if let Some(kind) = self.search_tab.yt_kind() {
            let kind_str = kind.to_string();
            Task::perform(
                async move {
                    ytmusic::search_collections(&Value::String(q), &Value::String(kind_str)).await
                },
                Message::SearchCollectionsLoaded,
            )
        } else {
            Task::perform(
                async move { ytmusic::search(&Value::String(q)).await },
                Message::SearchSongsLoaded,
            )
        }
    }

    fn persist_directories(&mut self) {
        if let Some(store) = &self.store {
            if let Err(error) = store.save_directories(&json!(self.directories)) {
                self.set_toast(error, true);
            }
        }
    }

    // ========================================================================
    // Rendering Shell & Components
    // ========================================================================

    fn view(&self) -> Element<'_, Message> {
        let p = self.palette();

        let body: Element<'_, Message> = if self.show_now_playing {
            self.now_playing_view(p)
        } else {
            let header = self.page_header(p);
            let main_content = scrollable(
                column![header, self.page_view(p)]
                    .spacing(22)
                    .padding([24, 28])
                    .width(Length::Fill),
            )
            .style(scrollable_style(p))
            .height(Length::Fill);

            container(main_content)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(Background::Color(p.surface)),
                    ..container::Style::default()
                })
                .into()
        };

        let toast_banner = self.toast_view(p);
        let update_banner = self.update_banner_view(p);

        let right_col = column![toast_banner, update_banner, body]
            .width(Length::Fill)
            .height(Length::Fill);

        let shell = row![
            self.sidebar_view(p),
            vertical_rule(1).style(move |_| iced::widget::rule::Style {
                color: with_alpha(p.outline_variant, 0.55),
                width: 1,
                radius: border::Radius::from(0.0),
                fill_mode: iced::widget::rule::FillMode::Full,
            }),
            right_col,
        ]
        .height(Length::Fill);

        let mut root = column![shell];
        if self.current_track.is_some() {
            root = root.push(horizontal_rule(1).style(move |_| iced::widget::rule::Style {
                color: with_alpha(p.outline_variant, 0.6),
                width: 1,
                radius: border::Radius::from(0.0),
                fill_mode: iced::widget::rule::FillMode::Full,
            }));
            root = root.push(self.player_bar(p));
        }

        container(root)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(p.surface)),
                text_color: Some(p.on_surface),
                ..container::Style::default()
            })
            .into()
    }

    fn sidebar_view(&self, p: SignalPalette) -> Element<'_, Message> {
        let brand_mark = container(
            image(app_logo_handle())
                .width(Length::Fixed(40.0))
                .height(Length::Fixed(40.0))
                .content_fit(iced::ContentFit::Contain),
        )
        .width(Length::Fixed(40.0))
        .height(Length::Fixed(40.0))
        .center_x(Length::Fixed(40.0))
        .center_y(Length::Fixed(40.0))
        .style(move |_| container::Style {
            border: Border {
                color: with_alpha(p.primary, 0.25),
                width: 1.0,
                radius: border::Radius::from(10.0),
            },
            shadow: Shadow {
                color: with_alpha(p.primary, 0.15),
                offset: Vector::new(0.0, 0.0),
                blur_radius: 12.0,
            },
            ..container::Style::default()
        });

        let brand = row![
            brand_mark,
            column![
                text("TuneRust").size(17).color(p.on_surface),
                text("PERSONAL AUDIO SYSTEM")
                    .size(8)
                    .color(p.on_surface_variant),
            ]
            .spacing(2),
        ]
        .spacing(12)
        .align_y(Alignment::Center)
        .padding([12, 10]);

        let mut nav = column![brand].spacing(4);
        for page in Page::ALL {
            let active = self.page == page && !self.show_now_playing;
            let indicator = container(text(""))
                .width(Length::Fixed(3.0))
                .height(Length::Fixed(18.0))
                .style(move |_| container::Style {
                    background: if active {
                        Some(Background::Color(p.primary))
                    } else {
                        None
                    },
                    border: Border {
                        radius: border::Radius::from(2.0),
                        ..Border::default()
                    },
                    ..container::Style::default()
                });
            let label = row![
                indicator,
                text(page.label())
                    .size(14)
                    .color(if active { p.primary } else { p.on_surface_variant }),
            ]
            .spacing(10)
            .align_y(Alignment::Center);

            nav = nav.push(
                button(label)
                    .width(Length::Fill)
                    .padding([10, 10])
                    .style(ghost_button_style(p, active))
                    .on_press(Message::Navigate(page)),
            );
        }

        let eq_bars = row(EQ_BAR_HEIGHTS
            .into_iter()
            .map(|h| {
                container(text(""))
                    .width(Length::Fill)
                    .height(Length::Fixed(if self.is_playing { h } else { (h * 0.45).max(4.0) }))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(with_alpha(
                            p.primary,
                            if self.is_playing { 0.85 } else { 0.4 },
                        ))),
                        border: Border {
                            radius: border::Radius::from(999.0),
                            ..Border::default()
                        },
                        ..container::Style::default()
                    })
                    .into()
            })
            .collect::<Vec<Element<'_, Message>>>())
        .spacing(3)
        .align_y(Alignment::End)
        .height(Length::Fixed(22.0));

        let status_dot = container(text(""))
            .width(Length::Fixed(7.0))
            .height(Length::Fixed(7.0))
            .style(move |_| container::Style {
                background: Some(Background::Color(p.secondary)),
                border: Border {
                    radius: border::Radius::from(999.0),
                    ..Border::default()
                },
                ..container::Style::default()
            });

        let footer = column![
            horizontal_rule(1).style(move |_| iced::widget::rule::Style {
                color: with_alpha(p.outline_variant, 0.45),
                width: 1,
                radius: border::Radius::from(0.0),
                fill_mode: iced::widget::rule::FillMode::Full,
            }),
            row![
                status_dot,
                text(if self.is_playing {
                    "PLAYING AUDIO"
                } else {
                    "AUDIO CORE READY"
                })
                .size(9)
                .color(p.on_surface_variant),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
            eq_bars,
            row![
                text("SYSTEM").size(9).color(with_alpha(p.on_surface_variant, 0.7)),
                horizontal_space(),
                text(format!("v{APP_VERSION}"))
                    .size(9)
                    .color(with_alpha(p.on_surface_variant, 0.7)),
            ],
        ]
        .spacing(8)
        .padding([8, 6]);

        let sidebar_body = column![nav, iced::widget::vertical_space(), footer]
            .height(Length::Fill)
            .padding([14, 12]);

        container(sidebar_body)
            .width(Length::Fixed(232.0))
            .height(Length::Fill)
            .style(move |_| sidebar_style(p))
            .into()
    }

    fn page_header(&self, p: SignalPalette) -> Element<'_, Message> {
        column![
            text(self.page.kicker().to_uppercase())
                .size(10)
                .color(p.primary),
            row![
                text(self.page.label()).size(30).color(p.on_surface),
                text(".").size(30).color(p.primary),
            ]
            .align_y(Alignment::End),
            text(self.page.description())
                .size(13)
                .color(p.on_surface_variant),
        ]
        .spacing(4)
        .into()
    }

    fn toast_view(&self, p: SignalPalette) -> Element<'_, Message> {
        let Some((msg, is_error)) = &self.toast else {
            return container(text("")).height(Length::Shrink).into();
        };
        let msg = msg.clone();
        let is_err = *is_error;
        let bg = if is_err {
            p.error_container
        } else {
            p.primary_container
        };
        let fg = if is_err {
            p.on_error_container
        } else {
            p.on_primary_container
        };
        let border_c = if is_err { p.error } else { p.primary };
        container(
            row![
                text(msg).size(12).color(fg).width(Length::Fill),
                button(text("Dismiss").size(11).color(fg))
                    .padding([4, 10])
                    .style(ghost_button_style(p, false))
                    .on_press(Message::ClearToast),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([8, 16])
        .style(move |_| container::Style {
            background: Some(Background::Color(bg)),
            border: Border {
                color: with_alpha(border_c, 0.35),
                width: 1.0,
                radius: border::Radius::from(0.0),
            },
            ..container::Style::default()
        })
        .into()
    }

    fn update_banner_view(&self, p: SignalPalette) -> Element<'_, Message> {
        let Some(notice) = &self.update_notice else {
            return container(text("")).height(Length::Shrink).into();
        };
        let url = notice.url.clone();
        let version = notice.version.clone();
        container(
            row![
                text(format!("TuneRust v{version} is available."))
                    .size(12)
                    .color(p.on_primary_container)
                    .width(Length::Fill),
                button(text("View release").size(11))
                    .padding([4, 12])
                    .style(primary_button_style(p, 8.0))
                    .on_press(Message::OpenUrl(url)),
                button(ui_icon(UiIcon::Close, 14.0, p.on_primary_container))
                    .padding([2, 8])
                    .style(ghost_button_style(p, false))
                    .on_press(Message::DismissUpdate),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([8, 16])
        .style(move |_| container::Style {
            background: Some(Background::Color(p.primary_container)),
            border: Border {
                color: with_alpha(p.primary, 0.3),
                width: 1.0,
                radius: border::Radius::from(0.0),
            },
            ..container::Style::default()
        })
        .into()
    }

    fn artwork_box(&self, url: Option<&str>, size: f32, p: SignalPalette) -> Element<'_, Message> {
        let content: Element<'_, Message> = match url.and_then(|u| self.artwork_cache.get(u)) {
            Some(ArtworkState::Loaded(handle)) => image(handle.clone())
                .width(Length::Fixed(size))
                .height(Length::Fixed(size))
                .content_fit(iced::ContentFit::Cover)
                .into(),
            _ => ui_icon(UiIcon::Music, (size * 0.38).max(13.0), p.primary),
        };
        container(content)
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .center_x(Length::Fixed(size))
            .center_y(Length::Fixed(size))
            .style(move |_| container::Style {
                background: Some(Background::Color(p.surface_container_highest)),
                border: Border {
                    color: with_alpha(p.outline_variant, 0.55),
                    width: 1.0,
                    radius: border::Radius::from((size * 0.2).clamp(8.0, 16.0)),
                },
                ..container::Style::default()
            })
            .into()
    }

    fn page_view(&self, p: SignalPalette) -> Element<'_, Message> {
        if let Some((origin, item)) = &self.selected_collection {
            if *origin == self.page {
                return self.collection_detail_view(item, p);
            }
        }
        match self.page {
            Page::Home => self.home_view(p),
            Page::Search => self.search_view(p),
            Page::Spotify => self.spotify_view(p),
            Page::Recap => self.recap_view(p),
            Page::Library => self.library_view(p),
            Page::Podcasts => self.podcasts_view(p),
            Page::Marketplace => self.marketplace_view(p),
            Page::Settings => self.settings_view(p),
        }
    }

    // ========================================================================
    // Pages
    // ========================================================================

    fn home_view(&self, p: SignalPalette) -> Element<'_, Message> {
        let hero = container(
            row![
                column![
                    text("LIVE AUDIO WORKSPACE").size(10).color(p.primary),
                    text("Your music, zero noise.")
                        .size(28)
                        .color(p.on_surface),
                    text("Stream YouTube Music feeds, manage local FLAC/MP3 folders, and track private listening recaps.")
                        .size(13)
                        .color(p.on_surface_variant),
                    row![
                        button(text("Search catalog").size(13))
                            .padding([10, 18])
                            .style(primary_button_style(p, 10.0))
                            .on_press(Message::Navigate(Page::Search)),
                        button(text("Open Library").size(13))
                            .padding([10, 16])
                            .style(secondary_button_style(p, false))
                            .on_press(Message::Navigate(Page::Library)),
                        button(text(if self.home_loading { "Refreshing…" } else { "Refresh Feed" }).size(13))
                            .padding([10, 16])
                            .style(secondary_button_style(p, false))
                            .on_press(Message::LoadHomeFeed(self.home_mood_params.clone())),
                    ]
                    .spacing(10),
                ]
                .spacing(12)
                .width(Length::Fill),
            ]
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([24, 26])
        .style(move |_| hero_style(p));

        let stats = row![
            self.stat_panel("LOCAL TRACKS", self.tracks.len().to_string(), p.primary, p),
            self.stat_panel("FAVORITES", self.favorites.len().to_string(), p.secondary, p),
            self.stat_panel("PLAYLISTS", self.playlists.len().to_string(), p.tertiary, p),
            self.stat_panel(
                "LISTEN TIME",
                format_duration_short(self.total_listening_seconds),
                p.on_surface,
                p,
            ),
        ]
        .spacing(12);

        let mut content = column![hero, stats].spacing(22);

        // Mood chips from live YTMusic feed
        if !self.home_chips.is_empty() {
            let mut chip_row = row![button(text("All").size(12))
                .padding([6, 14])
                .style(secondary_button_style(p, self.home_mood_params.is_empty()))
                .on_press(Message::LoadHomeFeed(String::new()))]
            .spacing(8);
            for (label, params) in self.home_chips.iter().take(7) {
                let active = self.home_mood_params == *params;
                chip_row = chip_row.push(
                    button(text(label.clone()).size(12))
                        .padding([6, 14])
                        .style(secondary_button_style(p, active))
                        .on_press(Message::LoadHomeFeed(params.clone())),
                );
            }
            content = content.push(
                scrollable(chip_row)
                    .direction(scrollable::Direction::Horizontal(
                        scrollable::Scrollbar::new().width(0).scroller_width(0),
                    ))
                    .style(scrollable_style(p)),
            );
        }

        // Live YTMusic shelves
        for shelf in self.home_shelves.iter().take(3) {
            content = content.push(text(shelf.title.clone()).size(18).color(p.on_surface));
            let mut items_row = row![].spacing(12);
            for item in shelf.items.iter().take(6) {
                items_row = items_row.push(self.shelf_card(item, Page::Home, p));
            }
            content = content.push(
                scrollable(items_row)
                    .direction(scrollable::Direction::Horizontal(
                        scrollable::Scrollbar::new().width(3).scroller_width(3),
                    ))
                    .style(scrollable_style(p)),
            );
        }

        // Category pills + live tracks
        let mut cat_pills = row![].spacing(8);
        for (id, label) in FALLBACK_CATEGORIES {
            let active = self.active_category == id;
            cat_pills = cat_pills.push(
                button(text(label).size(12))
                    .padding([6, 12])
                    .style(secondary_button_style(p, active))
                    .on_press(Message::SelectCategory(id.to_string())),
            );
        }
        content = content.push(text("Live Charts").size(18).color(p.on_surface));
        content = content.push(cat_pills);

        if self.category_loading {
            content = content.push(
                text("Loading tracks…")
                    .size(13)
                    .color(p.on_surface_variant),
            );
        } else if !self.category_tracks.is_empty() {
            let list = self.category_tracks.clone();
            let mut rows = column![].spacing(6);
            for (idx, track) in self.category_tracks.iter().take(8).enumerate() {
                rows = rows.push(self.track_row(track, list.clone(), idx, p));
            }
            content = content.push(rows);
        }

        // Local recently added
        content = content.push(text("Local Library").size(18).color(p.on_surface));
        if self.tracks.is_empty() {
            content = content.push(
                container(
                    row![
                        column![
                            text("No local folders yet").size(15).color(p.on_surface),
                            text("Add a music folder to play FLAC, MP3, WAV, M4A, OGG, and Opus natively via rodio.")
                                .size(12)
                                .color(p.on_surface_variant),
                        ]
                        .spacing(4)
                        .width(Length::Fill),
                        button(text("Add Folder").size(12))
                            .padding([8, 16])
                            .style(primary_button_style(p, 10.0))
                            .on_press(Message::ChooseMusicFolder),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(12),
                )
                .width(Length::Fill)
                .padding(18)
                .style(move |_| card_style(p, 14.0)),
            );
        } else {
            let list = self.tracks.clone();
            let mut rows = column![].spacing(6);
            for (idx, track) in self.tracks.iter().take(6).enumerate() {
                rows = rows.push(self.track_row(track, list.clone(), idx, p));
            }
            content = content.push(rows);
        }

        content.into()
    }

    fn shelf_card(&self, item: &CollectionItem, origin: Page, p: SignalPalette) -> Element<'_, Message> {
        let on_press = if item.kind == "song" {
            Message::PlayTrack(Track {
                id: item.id.clone(),
                title: item.title.clone(),
                artist: item.subtitle.clone(),
                album: None,
                thumbnail: Some(item.thumbnail.clone()),
                duration: 0.0,
                source: "youtube".to_string(),
                path: None,
                stream_url: None,
            })
        } else {
            Message::OpenCollection(origin, item.clone())
        };

        button(
            column![
                self.artwork_box(Some(&item.thumbnail), 124.0, p),
                text(limit_chars(&item.title, 22))
                    .size(13)
                    .color(p.on_surface),
                text(limit_chars(&item.subtitle, 24))
                    .size(11)
                    .color(p.on_surface_variant),
            ]
            .spacing(6)
            .width(Length::Fixed(132.0)),
        )
        .padding(10)
        .style(secondary_button_style(p, false))
        .on_press(on_press)
        .into()
    }

    fn collection_detail_view(&self, item: &CollectionItem, p: SignalPalette) -> Element<'_, Message> {
        let list = self.collection_tracks.clone();
        let mut content = column![
            button(icon_text(UiIcon::Back, "Back", 12.0, p.primary))
                .padding([6, 12])
                .style(ghost_button_style(p, false))
                .on_press(Message::CloseCollection),
            container(
                row![
                    self.artwork_box(Some(&item.thumbnail), 96.0, p),
                    column![
                        text(item.kind.to_uppercase()).size(10).color(p.primary),
                        text(item.title.clone()).size(24).color(p.on_surface),
                        text(item.subtitle.clone())
                            .size(13)
                            .color(p.on_surface_variant),
                    ]
                    .spacing(6)
                    .width(Length::Fill),
                ]
                .spacing(16)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding(18)
            .style(move |_| card_style(p, 16.0)),
            self.playlist_controls(list.clone(), p),
        ]
        .spacing(16);

        if self.collection_loading {
            content = content.push(text("Loading tracks…").size(13).color(p.on_surface_variant));
        } else {
            let mut rows = column![].spacing(6);
            for (idx, track) in self.collection_tracks.iter().enumerate() {
                rows = rows.push(self.track_row(track, list.clone(), idx, p));
            }
            content = content.push(rows);
        }
        content.into()
    }

    fn search_view(&self, p: SignalPalette) -> Element<'_, Message> {
        let search_bar = row![
            text_input(
                "Search songs, albums, artists, playlists, or local files…",
                &self.search_query,
            )
            .padding([11, 14])
            .style(input_style(p))
            .on_input(Message::SearchChanged)
            .on_submit(Message::SubmitSearch)
            .width(Length::Fill),
            button(text(if self.search_loading { "Searching…" } else { "Search" }).size(13))
                .padding([11, 20])
                .style(primary_button_style(p, 10.0))
                .on_press(Message::SubmitSearch),
        ]
        .spacing(10);

        let tabs = row(SearchTab::ALL
            .into_iter()
            .map(|tab| {
                button(text(tab.label()).size(12))
                    .padding([7, 14])
                    .style(secondary_button_style(p, self.search_tab == tab))
                    .on_press(Message::SearchTabSelected(tab))
                    .into()
            })
            .collect::<Vec<Element<'_, Message>>>())
        .spacing(8);

        let mut content = column![search_bar, tabs].spacing(16);

        match self.search_tab {
            SearchTab::Local => {
                let query = self.search_query.trim().to_lowercase();
                let matches: Vec<Track> = self
                    .tracks
                    .iter()
                    .filter(|t| {
                        query.is_empty()
                            || t.title.to_lowercase().contains(&query)
                            || t.artist.to_lowercase().contains(&query)
                            || t.album
                                .as_deref()
                                .unwrap_or_default()
                                .to_lowercase()
                                .contains(&query)
                    })
                    .cloned()
                    .collect();
                content = content.push(
                    text(format!("{} local matches", matches.len()))
                        .size(12)
                        .color(p.on_surface_variant),
                );
                let mut rows = column![].spacing(6);
                for (idx, track) in matches.iter().enumerate() {
                    rows = rows.push(self.track_row(track, matches.clone(), idx, p));
                }
                content = content.push(rows);
            }
            SearchTab::Songs => {
                if self.search_loading {
                    content = content.push(text("Searching YouTube Music…").size(13).color(p.on_surface_variant));
                } else if self.search_tracks.is_empty() {
                    content = content.push(
                        text("Enter a query above to search YouTube Music songs.")
                            .size(13)
                            .color(p.on_surface_variant),
                    );
                } else {
                    let list = self.search_tracks.clone();
                    let mut rows = column![].spacing(6);
                    for (idx, track) in self.search_tracks.iter().enumerate() {
                        rows = rows.push(self.track_row(track, list.clone(), idx, p));
                    }
                    content = content.push(rows);
                }
            }
            _ => {
                if self.search_loading {
                    content = content.push(text("Searching collections…").size(13).color(p.on_surface_variant));
                } else if self.search_collections.is_empty() {
                    content = content.push(
                        text("Submit a search query to browse albums, artists, or playlists.")
                            .size(13)
                            .color(p.on_surface_variant),
                    );
                } else {
                    let mut cards = column![].spacing(8);
                    for item in &self.search_collections {
                        cards = cards.push(
                            button(
                                row![
                                    self.artwork_box(Some(&item.thumbnail), 52.0, p),
                                    column![
                                        text(item.title.clone()).size(14).color(p.on_surface),
                                        text(item.subtitle.clone())
                                            .size(12)
                                            .color(p.on_surface_variant),
                                    ]
                                    .spacing(3)
                                    .width(Length::Fill),
                                    text(item.kind.to_uppercase()).size(10).color(p.primary),
                                ]
                                .spacing(12)
                                .align_y(Alignment::Center),
                            )
                            .width(Length::Fill)
                            .padding(10)
                            .style(secondary_button_style(p, false))
                            .on_press(Message::OpenCollection(Page::Search, item.clone())),
                        );
                    }
                    content = content.push(cards);
                }
            }
        }

        content.into()
    }

    fn spotify_view(&self, p: SignalPalette) -> Element<'_, Message> {
        let status_label = if self.spotify_connected {
            format!(
                "Connected{}",
                self.spotify_user_label
                    .as_deref()
                    .map(|u| format!(" as {u}"))
                    .unwrap_or_default()
            )
        } else {
            "Not connected".to_string()
        };

        let header = container(
            column![
                text("SPOTIFY BRIDGE").size(10).color(p.primary),
                text(status_label).size(18).color(p.on_surface),
                text("Sign in with the built-in Spotify Web Player window. TuneRust captures the web-player Bearer token, refreshes it from the saved browser session, and resolves Spotify tracks through YouTube Music without streaming audio from Spotify.")
                    .size(13)
                    .color(p.on_surface_variant),
            ]
            .spacing(10),
        )
        .width(Length::Fill)
        .padding(22)
        .style(move |_| card_style(p, 16.0));

        let mut content = column![header].spacing(16);

        if self.spotify_connected {
            let account_card = container(
                row![
                    self.artwork_box(self.spotify_user_avatar.as_deref(), 52.0, p),
                    column![
                        text(
                            self.spotify_user_label
                                .as_deref()
                                .unwrap_or("Spotify User")
                        )
                        .size(15)
                        .color(p.on_surface),
                        text("Spotify Web Player session active. The access token refreshes automatically from the saved web session.")
                            .size(12)
                            .color(p.on_surface_variant),
                    ]
                    .spacing(4)
                    .width(Length::Fill),
                    button(
                        text(if self.spotify_busy {
                            "Disconnecting..."
                        } else {
                            "Disconnect"
                        })
                        .size(12),
                    )
                    .padding([8, 16])
                    .style(danger_button_style(p))
                    .on_press_maybe(if !self.spotify_busy {
                        Some(Message::SpotifyDisconnect)
                    } else {
                        None
                    }),
                ]
                .spacing(14)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding(18)
            .style(move |_| card_style(p, 14.0));
            content = content.push(account_card);

            let mut tabs = row![].spacing(8);
            for tab in SpotifyTab::ALL {
                tabs = tabs.push(
                    button(text(tab.label()).size(12))
                        .padding([7, 14])
                        .style(if self.spotify_tab == tab {
                            primary_button_style_boxed(p, 8.0)
                        } else {
                            ghost_button_style_boxed(p)
                        })
                        .on_press(Message::SpotifyTabSelected(tab)),
                );
            }
            tabs = tabs.push(horizontal_space());
            let refreshing = self.spotify_liked_loading || self.spotify_playlists_loading;
            tabs = tabs.push(
                button(
                    text(if refreshing {
                        "Refreshing..."
                    } else {
                        "Refresh library"
                    })
                    .size(12),
                )
                .padding([7, 14])
                .style(secondary_button_style(p, false))
                .on_press_maybe(if !refreshing && !self.spotify_busy {
                    Some(Message::SpotifyReloadLibrary)
                } else {
                    None
                }),
            );
            content = content.push(tabs);

            if let Some(banner) = self.spotify_error_banner(p) {
                content = content.push(banner);
            }

            match self.spotify_tab {
                SpotifyTab::Liked => content = content.push(self.spotify_liked_view(p)),
                SpotifyTab::Playlists => content = content.push(self.spotify_playlists_view(p)),
            }
        } else {
            let connect_card = container(
                column![
                    text("Connect Spotify Web Player").size(15).color(p.on_surface),
                    text("Click Connect to open the Spotify sign-in popup. The popup uses a persistent local web session, captures the Bearer token from Spotify web-player requests, and stores it securely in your local library data.")
                        .size(12)
                        .color(p.on_surface_variant),
                    text(if self.spotify_busy {
                        "Waiting for Spotify sign-in... Complete sign-in in the popup. If the token is not captured automatically, open a playlist or start a track in the Spotify window."
                    } else {
                        "Your Liked Songs and playlists will appear here after sign-in. The next launch refreshes the token from the saved web session."
                    })
                    .size(12)
                    .color(if self.spotify_busy {
                        p.primary
                    } else {
                        p.on_surface_variant
                    }),
                    row![
                        button(
                            text(if self.spotify_busy {
                                "Waiting for sign-in..."
                            } else {
                                "Connect with Spotify"
                            })
                            .size(13),
                        )
                        .padding([9, 18])
                        .style(primary_button_style(p, 10.0))
                        .on_press_maybe(if !self.spotify_busy {
                            Some(Message::SpotifyConnect)
                        } else {
                            None
                        }),
                    ]
                    .spacing(10),
                ]
                .spacing(12),
            )
            .width(Length::Fill)
            .padding(18)
            .style(move |_| card_style(p, 14.0));

            content = content.push(connect_card);
            if let Some(banner) = self.spotify_error_banner(p) {
                content = content.push(banner);
            }
        }

        content.into()
    }

    fn spotify_error_banner(&self, p: SignalPalette) -> Option<Element<'_, Message>> {
        let error = self.spotify_error.clone()?;
        let retry = if self.spotify_connected {
            Message::SpotifyReloadLibrary
        } else {
            Message::SpotifyConnect
        };
        Some(
            container(
                row![
                    text(error)
                        .size(12)
                        .color(p.on_error_container)
                        .width(Length::Fill),
                    button(text("Retry").size(11))
                        .padding([6, 12])
                        .style(secondary_button_style(p, false))
                        .on_press(retry),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([10, 14])
            .style(move |_| container::Style {
                background: Some(Background::Color(p.error_container)),
                text_color: Some(p.on_error_container),
                border: Border {
                    color: with_alpha(p.error, 0.45),
                    width: 1.0,
                    radius: border::Radius::from(10.0),
                },
                ..container::Style::default()
            })
            .into(),
        )
    }

    fn spotify_liked_view(&self, p: SignalPalette) -> Element<'_, Message> {
        if self.spotify_liked_loading && self.spotify_liked.is_empty() {
            return text("Loading Spotify liked songs...")
                .size(13)
                .color(p.on_surface_variant)
                .into();
        }
        if self.spotify_liked.is_empty() {
            return container(
                text(if self.spotify_liked_loaded {
                    "No liked songs were found in your Spotify library."
                } else {
                    "Liked songs have not loaded yet. Click Refresh library to try again."
                })
                .size(13)
                .color(p.on_surface_variant),
            )
            .width(Length::Fill)
            .padding(18)
            .style(move |_| card_style(p, 14.0))
            .into();
        }

        let header = row![
            text(format!("Liked Songs - {} tracks", self.spotify_liked.len()))
                .size(15)
                .color(p.on_surface),
            horizontal_space(),
            if self.spotify_liked_loading {
                text("Refreshing...").size(11).color(p.on_surface_variant)
            } else {
                text("").size(11)
            },
        ]
        .align_y(Alignment::Center);

        let list = self.spotify_liked.clone();
        let controls = self.playlist_controls(list.clone(), p);
        let mut rows = column![].spacing(6);
        for (idx, track) in self.spotify_liked.iter().enumerate() {
            rows = rows.push(self.track_row(track, list.clone(), idx, p));
        }
        column![header, controls, rows].spacing(8).into()
    }

    fn spotify_playlists_view(&self, p: SignalPalette) -> Element<'_, Message> {
        if let Some(playlist) = &self.spotify_selected_playlist {
            return self.spotify_playlist_detail_view(playlist, p);
        }
        if self.spotify_playlists_loading && self.spotify_playlists.is_empty() {
            return text("Loading Spotify playlists...")
                .size(13)
                .color(p.on_surface_variant)
                .into();
        }
        if self.spotify_playlists.is_empty() {
            return container(
                text(if self.spotify_playlists_loaded {
                    "No playlists were found in your Spotify library."
                } else {
                    "Playlists have not loaded yet. Click Refresh library to try again."
                })
                .size(13)
                .color(p.on_surface_variant),
            )
            .width(Length::Fill)
            .padding(18)
            .style(move |_| card_style(p, 14.0))
            .into();
        }

        let header = row![
            text(format!("Playlists - {}", self.spotify_playlists.len()))
                .size(15)
                .color(p.on_surface),
            horizontal_space(),
            if self.spotify_playlists_loading {
                text("Refreshing...").size(11).color(p.on_surface_variant)
            } else {
                text("").size(11)
            },
        ]
        .align_y(Alignment::Center);

        let mut list = column![].spacing(8);
        for playlist in &self.spotify_playlists {
            let name = if playlist.name.trim().is_empty() {
                "Untitled playlist".to_string()
            } else {
                playlist.name.clone()
            };
            let count_label = match playlist.track_count {
                Some(count) => format!(
                    "{count} track{}",
                    if count == 1 { "" } else { "s" }
                ),
                None => "Track count unavailable".to_string(),
            };
            let subtitle = playlist
                .description
                .as_deref()
                .map(str::trim)
                .filter(|description| !description.is_empty())
                .map(|description| {
                    format!("{count_label} - {}", limit_chars(description, 90))
                })
                .unwrap_or(count_label);
            let card = button(
                container(
                    row![
                        self.artwork_box(playlist.thumbnail.as_deref(), 56.0, p),
                        column![
                            text(limit_chars(&name, 60)).size(14).color(p.on_surface),
                            text(subtitle).size(11).color(p.on_surface_variant),
                        ]
                        .spacing(3)
                        .width(Length::Fill),
                        text("Open").size(11).color(p.primary),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .padding([8, 10]),
            )
            .padding(0)
            .style(secondary_button_style(p, false))
            .on_press(Message::SpotifyOpenPlaylist(playlist.clone()));
            list = list.push(card);
        }
        column![header, list].spacing(8).into()
    }

    fn spotify_playlist_detail_view(
        &self,
        playlist: &SpotifyPlaylist,
        p: SignalPalette,
    ) -> Element<'_, Message> {
        let name = if playlist.name.trim().is_empty() {
            "Untitled playlist".to_string()
        } else {
            playlist.name.clone()
        };
        let count_label = match playlist.track_count {
            Some(count) => format!(
                "{} track{} in this playlist",
                count,
                if count == 1 { "" } else { "s" }
            ),
            None => "Track count unavailable".to_string(),
        };

        let mut info = column![
            text("SPOTIFY PLAYLIST").size(10).color(p.primary),
            text(limit_chars(&name, 90)).size(22).color(p.on_surface),
            text(count_label).size(12).color(p.on_surface_variant),
        ]
        .spacing(5)
        .width(Length::Fill);
        if let Some(description) = playlist
            .description
            .as_deref()
            .map(str::trim)
            .filter(|description| !description.is_empty())
        {
            info = info.push(
                text(limit_chars(description, 220))
                    .size(12)
                    .color(p.on_surface_variant),
            );
        }

        let mut body = column![
            button(icon_text(UiIcon::Back, "Back to playlists", 12.0, p.primary))
                .padding([6, 12])
                .style(ghost_button_style(p, false))
                .on_press(Message::SpotifyBackToPlaylists),
            container(
                row![
                    self.artwork_box(playlist.thumbnail.as_deref(), 96.0, p),
                    info,
                ]
                .spacing(16)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding(18)
            .style(move |_| card_style(p, 16.0)),
        ]
        .spacing(14);
        body = body.push(self.playlist_controls(self.spotify_playlist_tracks.clone(), p));

        if self.spotify_playlist_loading {
            body = body.push(
                text("Loading playlist tracks...")
                    .size(13)
                    .color(p.on_surface_variant),
            );
        } else if self.spotify_playlist_tracks.is_empty() {
            body = body.push(
                text("This playlist has no playable tracks.")
                    .size(13)
                    .color(p.on_surface_variant),
            );
        } else {
            let list = self.spotify_playlist_tracks.clone();
            let mut rows = column![].spacing(6);
            for (idx, track) in self.spotify_playlist_tracks.iter().enumerate() {
                rows = rows.push(self.track_row(track, list.clone(), idx, p));
            }
            body = body.push(rows);
        }
        body.into()
    }

    fn recap_view(&self, p: SignalPalette) -> Element<'_, Message> {
        let (_, _, period_label) = recap_period_range(self.recap_period, self.recap_offset);

        let toggle = container(
            row![
                button(text("Month").size(12))
                    .padding([6, 14])
                    .style(if self.recap_period == RecapPeriod::Month {
                        primary_button_style_boxed(p, 8.0)
                    } else {
                        ghost_button_style_boxed(p)
                    })
                    .on_press(Message::RecapPeriodChanged(RecapPeriod::Month)),
                button(text("Year").size(12))
                    .padding([6, 14])
                    .style(if self.recap_period == RecapPeriod::Year {
                        primary_button_style_boxed(p, 8.0)
                    } else {
                        ghost_button_style_boxed(p)
                    })
                    .on_press(Message::RecapPeriodChanged(RecapPeriod::Year)),
            ]
            .spacing(4),
        )
        .padding(4)
        .style(move |_| card_style(p, 10.0));

        let nav_bar = container(
            row![
                button(icon_text(UiIcon::Back, "Prev", 12.0, p.on_surface))
                    .padding([6, 12])
                    .style(ghost_button_style(p, false))
                    .on_press(Message::RecapShift(-1)),
                horizontal_space(),
                text(period_label.to_uppercase()).size(12).color(p.on_surface),
                horizontal_space(),
                button(icon_text(UiIcon::Forward, "Next", 12.0, p.on_surface))
                    .padding([6, 12])
                    .style(ghost_button_style(p, false))
                    .on_press_maybe(if self.recap_offset < 0 {
                        Some(Message::RecapShift(1))
                    } else {
                        None
                    }),
            ]
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([10, 14])
        .style(move |_| card_style(p, 12.0));

        let plays = self.recap_data["playCount"].as_u64().unwrap_or(0);
        let listen_secs = self.recap_data["listeningSeconds"].as_f64().unwrap_or(0.0);
        let unique_tracks = self.recap_data["uniqueTracks"].as_u64().unwrap_or(0);
        let unique_artists = self.recap_data["uniqueArtists"].as_u64().unwrap_or(0);

        let stats = row![
            self.stat_panel("PLAYS", plays.to_string(), p.primary, p),
            self.stat_panel(
                "LISTENING TIME",
                format_duration_short(listen_secs),
                p.secondary,
                p,
            ),
            self.stat_panel("UNIQUE TRACKS", unique_tracks.to_string(), p.tertiary, p),
            self.stat_panel("UNIQUE ARTISTS", unique_artists.to_string(), p.on_surface, p),
        ]
        .spacing(12);

        let mut top_tracks_col = column![text("Top Tracks").size(16).color(p.on_surface)].spacing(8);
        if let Some(items) = self.recap_data["topTracks"].as_array() {
            if items.is_empty() {
                top_tracks_col = top_tracks_col.push(
                    text("No listening events recorded for this period yet.")
                        .size(12)
                        .color(p.on_surface_variant),
                );
            } else {
                for (i, item) in items.iter().take(10).enumerate() {
                    let title = item["title"].as_str().unwrap_or("Unknown").to_string();
                    let artist = item["artist"].as_str().unwrap_or("Unknown").to_string();
                    let count = item["plays"].as_u64().unwrap_or(0);
                    top_tracks_col = top_tracks_col.push(
                        row![
                            text(format!("{:02}", i + 1)).size(12).color(p.primary),
                            column![
                                text(title).size(13).color(p.on_surface),
                                text(artist).size(11).color(p.on_surface_variant),
                            ]
                            .width(Length::Fill),
                            text(format!("{count} plays"))
                                .size(12)
                                .color(p.on_surface_variant),
                        ]
                        .spacing(12)
                        .align_y(Alignment::Center),
                    );
                }
            }
        }

        let mut top_artists_col = column![text("Top Artists").size(16).color(p.on_surface)].spacing(8);
        if let Some(items) = self.recap_data["topArtists"].as_array() {
            if items.is_empty() {
                top_artists_col = top_artists_col.push(
                    text("Play tracks to build your artist breakdown.")
                        .size(12)
                        .color(p.on_surface_variant),
                );
            } else {
                for (i, item) in items.iter().take(10).enumerate() {
                    let name = item["name"].as_str().unwrap_or("Unknown").to_string();
                    let count = item["plays"].as_u64().unwrap_or(0);
                    top_artists_col = top_artists_col.push(
                        row![
                            text(format!("{:02}", i + 1)).size(12).color(p.secondary),
                            text(name).size(13).color(p.on_surface).width(Length::Fill),
                            text(format!("{count} plays"))
                                .size(12)
                                .color(p.on_surface_variant),
                        ]
                        .spacing(12)
                        .align_y(Alignment::Center),
                    );
                }
            }
        }

        let panels = row![
            container(top_tracks_col)
                .width(Length::FillPortion(1))
                .padding(18)
                .style(move |_| card_style(p, 14.0)),
            container(top_artists_col)
                .width(Length::FillPortion(1))
                .padding(18)
                .style(move |_| card_style(p, 14.0)),
        ]
        .spacing(14);

        column![row![horizontal_space(), toggle], nav_bar, stats, panels]
            .spacing(16)
            .into()
    }

    fn library_view(&self, p: SignalPalette) -> Element<'_, Message> {
        let actions = row![
            button(text("Add Music Folder").size(12))
                .padding([9, 16])
                .style(primary_button_style(p, 10.0))
                .on_press(Message::ChooseMusicFolder),
            button(text(if self.scanning { "Scanning…" } else { "Rescan" }).size(12))
                .padding([9, 14])
                .style(secondary_button_style(p, false))
                .on_press(Message::RescanLibrary),
            horizontal_space(),
            text(format!("{} folders · {} tracks", self.directories.len(), self.tracks.len()))
                .size(12)
                .color(p.on_surface_variant),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        let tabs = row(LibraryTab::ALL
            .into_iter()
            .map(|tab| {
                let count = match tab {
                    LibraryTab::Local => self.tracks.len(),
                    LibraryTab::Favorites => self.favorites.len(),
                    LibraryTab::Playlists => self.playlists.len(),
                };
                button(text(format!("{} ({count})", tab.label())).size(12))
                    .padding([7, 14])
                    .style(secondary_button_style(p, self.library_tab == tab))
                    .on_press(Message::LibraryTabSelected(tab))
                    .into()
            })
            .collect::<Vec<Element<'_, Message>>>())
        .spacing(8);

        let mut content = column![actions, tabs].spacing(16);

        match self.library_tab {
            LibraryTab::Local => {
                if self.tracks.is_empty() {
                    content = content.push(
                        container(
                            text("No local music yet. Add a folder to scan FLAC, MP3, WAV, OGG, M4A, AAC, and Opus files.")
                                .size(13)
                                .color(p.on_surface_variant),
                        )
                        .width(Length::Fill)
                        .padding(20)
                        .style(move |_| card_style(p, 14.0)),
                    );
                } else {
                    let list = self.tracks.clone();
                    let mut rows = column![].spacing(6);
                    for (idx, track) in self.tracks.iter().enumerate() {
                        rows = rows.push(self.track_row(track, list.clone(), idx, p));
                    }
                    content = content.push(rows);
                }
            }
            LibraryTab::Favorites => {
                if self.favorites.is_empty() {
                    content = content.push(
                        text("Tap the heart icon on any track to save it here.")
                            .size(13)
                            .color(p.on_surface_variant),
                    );
                } else {
                    let list = self.favorites.clone();
                    let mut rows = column![].spacing(6);
                    for (idx, track) in self.favorites.iter().enumerate() {
                        rows = rows.push(self.track_row(track, list.clone(), idx, p));
                    }
                    content = content.push(rows);
                }
            }
            LibraryTab::Playlists => {
                if let Some(pid) = &self.selected_playlist_id {
                    if let Some(pl) = self.playlists.iter().find(|pl| &pl.id == pid) {
                        let pl_id = pl.id.clone();
                        let tracks = pl.tracks.clone();
                        let mut view = column![
                            row![
                                button(icon_text(UiIcon::Back, "Playlists", 12.0, p.primary))
                                    .padding([6, 12])
                                    .style(ghost_button_style(p, false))
                                    .on_press(Message::OpenPlaylist(None)),
                                horizontal_space(),
                                button(text("Add current track").size(12))
                                    .padding([6, 14])
                                    .style(secondary_button_style(p, false))
                                    .on_press(Message::AddCurrentToPlaylist(pl_id.clone())),
                                button(text("Export M3U").size(12))
                                    .padding([6, 14])
                                    .style(secondary_button_style(p, false))
                                    .on_press(Message::ExportM3u(pl_id.clone())),
                                button(text("Delete").size(12))
                                    .padding([6, 14])
                                    .style(danger_button_style(p))
                                    .on_press(Message::DeletePlaylist(pl_id.clone())),
                            ]
                            .spacing(8)
                            .align_y(Alignment::Center),
                            text(pl.name.clone()).size(22).color(p.on_surface),
                            text(format!("{} tracks", pl.tracks.len()))
                                .size(12)
                                .color(p.on_surface_variant),
                            self.playlist_controls(tracks.clone(), p),
                        ]
                        .spacing(12);
                        for (idx, track) in tracks.iter().enumerate() {
                            view = view.push(
                                row![
                                    container(self.track_row(track, tracks.clone(), idx, p))
                                        .width(Length::Fill),
                                    button(text("Remove").size(11))
                                        .padding([6, 10])
                                        .style(danger_button_style(p))
                                        .on_press(Message::RemoveTrackFromPlaylist(
                                            pl_id.clone(),
                                            track.id.clone(),
                                        )),
                                ]
                                .spacing(8)
                                .align_y(Alignment::Center),
                            );
                        }
                        content = content.push(view);
                        return content.into();
                    }
                }

                content = content.push(
                    row![
                        text_input("New playlist name…", &self.playlist_name)
                            .padding([10, 14])
                            .style(input_style(p))
                            .on_input(Message::PlaylistNameChanged)
                            .on_submit(Message::CreatePlaylist)
                            .width(Length::Fill),
                        button(text("Create").size(12))
                            .padding([10, 18])
                            .style(primary_button_style(p, 10.0))
                            .on_press(Message::CreatePlaylist),
                        button(text("Import M3U").size(12))
                            .padding([10, 14])
                            .style(secondary_button_style(p, false))
                            .on_press(Message::ImportM3u),
                    ]
                    .spacing(10),
                );
                if self.playlists.is_empty() {
                    content = content.push(
                        text("Create a playlist to organize your music.")
                            .size(13)
                            .color(p.on_surface_variant),
                    );
                } else {
                    let mut list = column![].spacing(8);
                    for pl in &self.playlists {
                        let pl_id = pl.id.clone();
                        list = list.push(
                            container(
                                row![
                                    column![
                                        text(pl.name.clone()).size(15).color(p.on_surface),
                                        text(format!("{} tracks", pl.tracks.len()))
                                            .size(12)
                                            .color(p.on_surface_variant),
                                    ]
                                    .width(Length::Fill),
                                    button(text("Open").size(12))
                                        .padding([6, 14])
                                        .style(secondary_button_style(p, false))
                                        .on_press(Message::OpenPlaylist(Some(pl_id.clone()))),
                                    button(text("Export M3U").size(12))
                                        .padding([6, 12])
                                        .style(secondary_button_style(p, false))
                                        .on_press(Message::ExportM3u(pl_id.clone())),
                                    button(text("Delete").size(12))
                                        .padding([6, 12])
                                        .style(danger_button_style(p))
                                        .on_press(Message::DeletePlaylist(pl_id)),
                                ]
                                .spacing(10)
                                .align_y(Alignment::Center),
                            )
                            .width(Length::Fill)
                            .padding([12, 16])
                            .style(move |_| card_style(p, 12.0)),
                        );
                    }
                    content = content.push(list);
                }
            }
        }

        content.into()
    }

    fn podcasts_view(&self, p: SignalPalette) -> Element<'_, Message> {
        let mut content = column![row![
            text_input(
                "Search Apple Podcasts or paste an RSS feed URL…",
                &self.podcast_query,
            )
            .padding([10, 14])
            .style(input_style(p))
            .on_input(Message::PodcastSearchChanged)
            .on_submit(Message::PodcastSearch)
            .width(Length::Fill),
            button(text(if self.loading_podcasts { "Loading…" } else { "Search" }).size(12))
                .padding([10, 18])
                .style(primary_button_style(p, 10.0))
                .on_press(Message::PodcastSearch),
        ]
        .spacing(10)]
        .spacing(16);

        if let Some(feed) = &self.podcast_feed {
            let show = &feed["show"];
            content = content.push(
                button(icon_text(UiIcon::Back, "Back to Podcasts", 12.0, p.primary))
                    .padding([6, 12])
                    .style(ghost_button_style(p, false))
                    .on_press(Message::ClosePodcastFeed),
            );
            content = content.push(
                container(
                    column![
                        text(show["title"].as_str().unwrap_or("Podcast").to_string())
                            .size(22)
                            .color(p.on_surface),
                        text(show["author"].as_str().unwrap_or("Unknown creator").to_string())
                            .size(13)
                            .color(p.on_surface_variant),
                    ]
                    .spacing(4),
                )
                .width(Length::Fill)
                .padding(18)
                .style(move |_| card_style(p, 14.0)),
            );
            if let Some(episodes) = feed["episodes"].as_array() {
                let episode_tracks: Vec<Track> = episodes
                    .iter()
                    .take(40)
                    .filter_map(|ep| podcast_track(ep, show))
                    .collect();
                let mut ep_col = column![].spacing(6);
                for (idx, track) in episode_tracks.iter().enumerate() {
                    ep_col = ep_col.push(self.track_row(
                        track,
                        episode_tracks.clone(),
                        idx,
                        p,
                    ));
                }
                if episode_tracks.is_empty() {
                    ep_col = ep_col.push(
                        text("No audio episodes found in this feed.")
                            .size(13)
                            .color(p.on_surface_variant),
                    );
                }
                content = content.push(ep_col);
            }
        } else {
            for show in &self.podcast_results {
                let feed_url = show["feedUrl"].as_str().unwrap_or_default().to_string();
                let is_sub = self
                    .podcast_subscriptions
                    .iter()
                    .any(|item| item["feedUrl"].as_str() == Some(&feed_url));
                content = content.push(
                    container(
                        row![
                            self.artwork_box(show["artwork"].as_str(), 48.0, p),
                            column![
                                text(show["title"].as_str().unwrap_or("Podcast").to_string())
                                    .size(14)
                                    .color(p.on_surface),
                                text(show["author"].as_str().unwrap_or("Unknown creator").to_string())
                                    .size(12)
                                    .color(p.on_surface_variant),
                            ]
                            .spacing(3)
                            .width(Length::Fill),
                            button(text("Episodes").size(12))
                                .padding([6, 12])
                                .style(secondary_button_style(p, false))
                                .on_press(Message::OpenPodcastFeed(feed_url.clone())),
                            button(text(if is_sub { "Subscribed" } else { "Subscribe" }).size(12))
                                .padding([6, 12])
                                .style(secondary_button_style(p, is_sub))
                                .on_press(Message::SubscribePodcast(show.clone())),
                        ]
                        .spacing(12)
                        .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .padding([10, 14])
                    .style(move |_| card_style(p, 12.0)),
                );
            }
        }

        if !self.podcast_subscriptions.is_empty() {
            content = content.push(text("Subscriptions").size(17).color(p.on_surface));
            for show in &self.podcast_subscriptions {
                let feed_url = show["feedUrl"].as_str().unwrap_or_default().to_string();
                content = content.push(
                    container(
                        row![
                            text(show["title"].as_str().unwrap_or("Podcast").to_string())
                                .size(13)
                                .color(p.on_surface)
                                .width(Length::Fill),
                            button(text("Open").size(12))
                                .padding([5, 12])
                                .style(secondary_button_style(p, false))
                                .on_press(Message::OpenPodcastFeed(feed_url.clone())),
                            button(text("Remove").size(12))
                                .padding([5, 12])
                                .style(danger_button_style(p))
                                .on_press(Message::UnsubscribePodcast(feed_url)),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .padding([10, 14])
                    .style(move |_| card_style(p, 12.0)),
                );
            }
        }
        content.into()
    }

    fn marketplace_view(&self, p: SignalPalette) -> Element<'_, Message> {
        let items = marketplace::catalog();
        let mut content = column![].spacing(10);
        if let Some(items) = items.as_array() {
            for item in items {
                let id = item["id"].as_str().unwrap_or_default().to_string();
                let kind = item["kind"].as_str().unwrap_or_default().to_string();
                let installed = self.installed_addons[if kind == "theme" {
                    "themes"
                } else {
                    "extensions"
                }]
                .as_array()
                .is_some_and(|arr| arr.iter().any(|e| e.as_str() == Some(&id)));
                let action_label = if kind == "theme" {
                    if self.theme_mode.as_str() == id {
                        "Active"
                    } else {
                        "Apply Theme"
                    }
                } else if installed {
                    "Uninstall"
                } else {
                    "Install"
                };
                content = content.push(
                    container(
                        row![
                            column![
                                row![
                                    text(item["name"].as_str().unwrap_or("Package").to_string())
                                        .size(15)
                                        .color(p.on_surface),
                                    text(kind.to_uppercase()).size(9).color(p.primary),
                                ]
                                .spacing(8)
                                .align_y(Alignment::Center),
                                text(item["description"].as_str().unwrap_or_default().to_string())
                                    .size(12)
                                    .color(p.on_surface_variant),
                            ]
                            .spacing(4)
                            .width(Length::Fill),
                            button(text(action_label).size(12))
                                .padding([7, 14])
                                .style(secondary_button_style(p, installed || self.theme_mode.as_str() == id))
                                .on_press(if kind == "theme" {
                                    Message::ApplyTheme(id)
                                } else {
                                    Message::ToggleAddon(id, kind)
                                }),
                        ]
                        .spacing(12)
                        .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .padding([14, 18])
                    .style(move |_| card_style(p, 14.0)),
                );
            }
        }
        content.into()
    }

    fn settings_view(&self, p: SignalPalette) -> Element<'_, Message> {
        let tabs = row(SettingsTab::ALL
            .into_iter()
            .map(|tab| {
                button(text(tab.label()).size(12))
                    .padding([7, 14])
                    .style(secondary_button_style(p, self.settings_tab == tab))
                    .on_press(Message::SettingsTabSelected(tab))
                    .into()
            })
            .collect::<Vec<Element<'_, Message>>>())
        .spacing(8);

        let body: Element<'_, Message> = match self.settings_tab {
            SettingsTab::Appearance => {
                let swatches = row([ThemeMode::Dark, ThemeMode::Amoled, ThemeMode::Light]
                    .into_iter()
                    .map(|mode| {
                        let sp = SignalPalette::for_mode(mode);
                        let active = self.theme_mode == mode;
                        button(
                            column![
                                row![
                                    swatch_dot(sp.surface),
                                    swatch_dot(sp.primary),
                                    swatch_dot(sp.secondary),
                                    swatch_dot(sp.tertiary),
                                ]
                                .spacing(6),
                                text(mode.label())
                                    .size(13)
                                    .color(if active { p.primary } else { p.on_surface }),
                            ]
                            .spacing(10),
                        )
                        .padding(16)
                        .width(Length::FillPortion(1))
                        .style(secondary_button_style(p, active))
                        .on_press(Message::ApplyTheme(mode.as_str().to_string()))
                        .into()
                    })
                    .collect::<Vec<Element<'_, Message>>>())
                .spacing(12);

                container(
                    column![
                        text("Theme Palette").size(16).color(p.on_surface),
                        text("Instant native theme switching with Signal Dark, AMOLED Black, and Clean Light.")
                            .size(12)
                            .color(p.on_surface_variant),
                        swatches,
                    ]
                    .spacing(14),
                )
                .width(Length::Fill)
                .padding(20)
                .style(move |_| card_style(p, 14.0))
                .into()
            }
            SettingsTab::Integrations => {
                let discord_card = container(
                    row![
                        column![
                            text("Discord Rich Presence").size(15).color(p.on_surface),
                            text(if self.discord_configured {
                                "Show your current track and progress on Discord."
                            } else {
                                "Set DISCORD_CLIENT_ID at build or runtime to enable."
                            })
                            .size(12)
                            .color(p.on_surface_variant),
                        ]
                        .spacing(3)
                        .width(Length::Fill),
                        button(
                            text(if !self.discord_configured {
                                "Not Configured"
                            } else if self.discord_rpc_enabled {
                                "Enabled"
                            } else {
                                "Disabled"
                            })
                            .size(12),
                        )
                        .padding([7, 14])
                        .style(secondary_button_style(
                            p,
                            self.discord_configured && self.discord_rpc_enabled,
                        ))
                        .on_press_maybe(if self.discord_configured {
                            Some(Message::ToggleDiscordRpc)
                        } else {
                            None
                        }),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .padding(18)
                .style(move |_| card_style(p, 14.0));

                let listenbrainz_body: Element<'_, Message> = if self.listenbrainz_connected {
                    row![
                        text(format!("Connected as {}", self.listenbrainz_username))
                            .size(13)
                            .color(p.primary)
                            .width(Length::Fill),
                        button(text("Sign out").size(12))
                            .padding([7, 14])
                            .style(danger_button_style(p))
                            .on_press(Message::ListenBrainzLogout),
                    ]
                    .align_y(Alignment::Center)
                    .into()
                } else {
                    column![
                        text_input("ListenBrainz user token", &self.listenbrainz_input_token)
                            .secure(true)
                            .padding([9, 12])
                            .style(input_style(p))
                            .on_input(Message::ListenBrainzTokenChanged)
                            .on_submit(Message::ListenBrainzConnect),
                        button(text(if self.listenbrainz_busy { "Connecting…" } else { "Connect to ListenBrainz" }).size(12))
                            .padding([8, 16])
                            .style(primary_button_style(p, 10.0))
                            .on_press_maybe(if !self.listenbrainz_busy {
                                Some(Message::ListenBrainzConnect)
                            } else {
                                None
                            }),
                    ]
                    .spacing(10)
                    .into()
                };

                let listenbrainz_card = container(
                    column![
                        text("ListenBrainz Scrobbling").size(15).color(p.on_surface),
                        text("Free and open-source scrobbling. Paste your user token from listenbrainz.org/profile to send Now Playing updates and scrobbles.")
                            .size(12)
                            .color(p.on_surface_variant),
                        listenbrainz_body,
                    ]
                    .spacing(12),
                )
                .width(Length::Fill)
                .padding(18)
                .style(move |_| card_style(p, 14.0));

                let librefm_body: Element<'_, Message> = if self.librefm_connected {
                    row![
                        text(format!("Connected as {}", self.librefm_username))
                            .size(13)
                            .color(p.primary)
                            .width(Length::Fill),
                        button(text("Sign out").size(12))
                            .padding([7, 14])
                            .style(danger_button_style(p))
                            .on_press(Message::LibreFmLogout),
                    ]
                    .align_y(Alignment::Center)
                    .into()
                } else {
                    column![
                        text_input("Libre.fm username", &self.librefm_input_user)
                            .padding([9, 12])
                            .style(input_style(p))
                            .on_input(Message::LibreFmUserChanged),
                        text_input("Libre.fm password", &self.librefm_input_pass)
                            .secure(true)
                            .padding([9, 12])
                            .style(input_style(p))
                            .on_input(Message::LibreFmPassChanged)
                            .on_submit(Message::LibreFmConnect),
                        button(text(if self.librefm_busy { "Connecting..." } else { "Connect to Libre.fm" }).size(12))
                            .padding([8, 16])
                            .style(primary_button_style(p, 10.0))
                            .on_press_maybe(if !self.librefm_busy {
                                Some(Message::LibreFmConnect)
                            } else {
                                None
                            }),
                    ]
                    .spacing(10)
                    .into()
                };

                let librefm_card = container(
                    column![
                        text("Libre.fm Scrobbling").size(15).color(p.on_surface),
                        text("Free and open-source GNU FM scrobbling. Sign in with your Libre.fm account to send Now Playing updates and scrobbles.")
                            .size(12)
                            .color(p.on_surface_variant),
                        librefm_body,
                    ]
                    .spacing(12),
                )
                .width(Length::Fill)
                .padding(18)
                .style(move |_| card_style(p, 14.0));

                let youtube_body: Element<'_, Message> = if self.youtube_connected {
                    row![
                        text("Signed in with an authenticated InnerTube session.")
                            .size(13)
                            .color(p.primary)
                            .width(Length::Fill),
                        button(text("Sign out").size(12))
                            .padding([7, 14])
                            .style(danger_button_style(p))
                            .on_press(Message::YouTubeDisconnect),
                    ]
                    .align_y(Alignment::Center)
                    .into()
                } else {
                    column![
                        text("Optional: paste the Cookie header from music.youtube.com (or a SAPISID / __Secure-3PAPISID value) to personalize feeds and signed-in playback. The credential stays in your local data file and is hidden from backups.")
                            .size(11)
                            .color(p.on_surface_variant),
                        text_input(
                            "Cookie header (include SAPISID) or SAPISID value",
                            &self.youtube_cookie_input,
                        )
                        .secure(true)
                        .padding([9, 12])
                        .style(input_style(p))
                        .on_input(Message::YouTubeCookieChanged)
                        .on_submit(Message::YouTubeConnect),
                        button(text("Connect YouTube Music").size(12))
                            .padding([8, 16])
                            .style(primary_button_style(p, 10.0))
                            .on_press(Message::YouTubeConnect),
                    ]
                    .spacing(8)
                    .into()
                };
                let youtube_card = container(
                    column![
                        text("YouTube Music Account").size(15).color(p.on_surface),
                        text("Sign in for personalized YouTube Music searches and home feeds.")
                            .size(12)
                            .color(p.on_surface_variant),
                        youtube_body,
                    ]
                    .spacing(10),
                )
                .width(Length::Fill)
                .padding(18)
                .style(move |_| card_style(p, 14.0));

                let provider_row = row(ai::PROVIDERS
                    .iter()
                    .map(|provider| {
                        let label = match *provider {
                            "openrouter" => "OpenRouter",
                            "gemini" => "Google Gemini",
                            _ => "OpenAI",
                        };
                        button(text(label).size(12))
                            .padding([7, 14])
                            .style(secondary_button_style(p, self.ai_provider == *provider))
                            .on_press(Message::AiProviderSelected((*provider).to_string()))
                            .into()
                    })
                    .collect::<Vec<Element<'_, Message>>>())
                .spacing(8);
                let ai_card = container(
                    column![
                        text("AI Lyrics Translation").size(15).color(p.on_surface),
                        text("Translate lyrics with your own OpenAI, OpenRouter, or Google Gemini API key. The key is stored locally and never shown in the UI or exports.")
                            .size(12)
                            .color(p.on_surface_variant),
                        text("PROVIDER").size(9).color(p.on_surface_variant),
                        provider_row,
                        row![
                            text_input("Model", &self.ai_model)
                                .padding([9, 12])
                                .style(input_style(p))
                                .on_input(Message::AiModelChanged)
                                .width(Length::FillPortion(3)),
                            text_input("Target language", &self.ai_language)
                                .padding([9, 12])
                                .style(input_style(p))
                                .on_input(Message::AiLanguageChanged)
                                .width(Length::FillPortion(2)),
                        ]
                        .spacing(10),
                        text_input(
                            "API key (leave blank to keep the existing key)",
                            &self.ai_api_key_input,
                        )
                        .secure(true)
                        .padding([9, 12])
                        .style(input_style(p))
                        .on_input(Message::AiApiKeyChanged),
                        row![
                            button(text("Save AI Settings").size(12))
                                .padding([8, 16])
                                .style(primary_button_style(p, 10.0))
                                .on_press(Message::AiSaveConfig),
                            text(if self.ai_configured {
                                "API key configured"
                            } else {
                                "No API key configured"
                            })
                            .size(11)
                            .color(if self.ai_configured {
                                p.primary
                            } else {
                                p.on_surface_variant
                            }),
                        ]
                        .spacing(12)
                        .align_y(Alignment::Center),
                    ]
                    .spacing(10),
                )
                .width(Length::Fill)
                .padding(18)
                .style(move |_| card_style(p, 14.0));

                column![discord_card, listenbrainz_card, librefm_card, youtube_card, ai_card]
                    .spacing(14)
                    .into()
            }
            SettingsTab::Data => {
                let host_button: Element<'_, Message> = if self.together_hosting {
                    button(text("Stop Hosting").size(12))
                        .padding([8, 16])
                        .style(danger_button_style(p))
                        .on_press(Message::TogetherStopHost)
                        .into()
                } else {
                    button(text("Host Room").size(12))
                        .padding([8, 16])
                        .style(primary_button_style(p, 10.0))
                        .on_press(Message::TogetherHost)
                        .into()
                };
                let mut together_col = column![
                    row![
                        column![
                            text("Together Mode (LAN Sync)").size(15).color(p.on_surface),
                            text("Host or join a synchronized listening room over LAN or VPN using the built-in WebSocket server.")
                                .size(12)
                                .color(p.on_surface_variant),
                        ]
                        .spacing(3)
                        .width(Length::Fill),
                        host_button,
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                ]
                .spacing(10);
                if self.together_hosting {
                    if let Some(url) = &self.together_host_url {
                        together_col = together_col.push(
                            container(
                                row![
                                    text(url.clone()).size(12).color(p.on_surface),
                                    horizontal_space(),
                                    text(format!(
                                        "{} listener{} connected",
                                        self.together_clients,
                                        if self.together_clients == 1 { "" } else { "s" }
                                    ))
                                    .size(11)
                                    .color(p.primary),
                                ]
                                .spacing(12)
                                .align_y(Alignment::Center),
                            )
                            .width(Length::Fill)
                            .padding([10, 14])
                            .style(move |_| card_style(p, 10.0)),
                        );
                    }
                }
                let join_button: Element<'_, Message> = if self.together_connected_url.is_some() {
                    button(text("Leave Room").size(12))
                        .padding([8, 14])
                        .style(secondary_button_style(p, false))
                        .on_press(Message::TogetherLeave)
                        .into()
                } else {
                    button(text("Join Room").size(12))
                        .padding([8, 14])
                        .style(secondary_button_style(p, false))
                        .on_press(Message::TogetherJoin)
                        .into()
                };
                together_col = together_col.push(
                    row![
                        text_input("ws://192.168.x.x:47820", &self.together_join_input)
                            .padding([9, 12])
                            .style(input_style(p))
                            .on_input(Message::TogetherJoinChanged)
                            .on_submit(Message::TogetherJoin)
                            .width(Length::Fill),
                        join_button,
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                );
                if let Some(status) = &self.together_status {
                    together_col = together_col.push(text(status.clone()).size(12).color(p.primary));
                }
                if let Some(remote) = &self.together_remote_state {
                    let title = remote["track"]["title"]
                        .as_str()
                        .filter(|title| !title.is_empty())
                        .unwrap_or("Nothing playing yet");
                    let artist = remote["track"]["artist"].as_str().unwrap_or("");
                    let playing = remote["isPlaying"].as_bool().unwrap_or(false);
                    let position = format_time(remote["position"].as_f64().unwrap_or(0.0) as f32);
                    together_col = together_col.push(
                        container(
                            column![
                                text("ROOM PLAYBACK").size(9).color(p.primary),
                                text(title.to_string()).size(14).color(p.on_surface),
                                text(format!(
                                    "{} · {} · {}",
                                    if artist.is_empty() { "Unknown artist" } else { artist },
                                    if playing { "Playing" } else { "Paused" },
                                    position
                                ))
                                .size(12)
                                .color(p.on_surface_variant),
                            ]
                            .spacing(4),
                        )
                        .width(Length::Fill)
                        .padding([10, 14])
                        .style(move |_| card_style(p, 10.0)),
                    );
                }
                let together_card = container(together_col)
                    .width(Length::Fill)
                    .padding(18)
                    .style(move |_| card_style(p, 14.0));

                let mut backup_col = column![
                    row![
                        column![
                            text("Backup & Restore").size(15).color(p.on_surface),
                            text("Export or merge favorites, playlists, listening stats, and podcast subscriptions. Credentials are excluded from backups.")
                                .size(12)
                                .color(p.on_surface_variant),
                        ]
                        .spacing(3)
                        .width(Length::Fill),
                        button(text("Export JSON").size(12))
                            .padding([8, 14])
                            .style(primary_button_style(p, 10.0))
                            .on_press(Message::ExportBackup),
                        button(text("Import JSON").size(12))
                            .padding([8, 14])
                            .style(secondary_button_style(p, false))
                            .on_press(Message::ImportBackup),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                ]
                .spacing(10);
                if let Some(status) = &self.backup_status {
                    backup_col = backup_col.push(text(status.clone()).size(12).color(p.primary));
                }
                let backup_card = container(backup_col)
                    .width(Length::Fill)
                    .padding(18)
                    .style(move |_| card_style(p, 14.0));

                let m3u_card = container(
                    row![
                        column![
                            text("M3U Playlists").size(15).color(p.on_surface),
                            text("Import M3U/M3U8 playlists from Library → Playlists, and export any playlist as M3U8.")
                                .size(12)
                                .color(p.on_surface_variant),
                        ]
                        .spacing(3)
                        .width(Length::Fill),
                        button(text("Import M3U").size(12))
                            .padding([8, 14])
                            .style(secondary_button_style(p, false))
                            .on_press(Message::ImportM3u),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .padding(18)
                .style(move |_| card_style(p, 14.0));

                column![together_card, backup_card, m3u_card]
                    .spacing(14)
                    .into()
            }
            SettingsTab::About => container(
                column![
                    text(format!("TuneRust v{APP_VERSION}")).size(18).color(p.on_surface),
                    text("Native Rust desktop music player built with Iced 0.13 + rodio.")
                        .size(13)
                        .color(p.on_surface_variant),
                    text(format!("Data file: {}", data_file().display()))
                        .size(11)
                        .color(p.on_surface_variant),
                    text("License: GPL-3.0-only")
                        .size(12)
                        .color(p.on_surface_variant),
                    row![
                        button(text(if self.checking_updates { "Checking…" } else { "Check for Updates" }).size(12))
                            .padding([8, 16])
                            .style(primary_button_style(p, 10.0))
                            .on_press(Message::CheckUpdates),
                        text(self.update_status.as_deref().unwrap_or(""))
                            .size(12)
                            .color(p.primary),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                ]
                .spacing(10),
            )
            .width(Length::Fill)
            .padding(20)
            .style(move |_| card_style(p, 14.0))
            .into(),
        };

        column![tabs, body].spacing(16).into()
    }

    // ========================================================================
    // Shared Track Row, MiniPlayer, and Now Playing Overlay
    // ========================================================================

    fn stat_panel<'a>(
        &self,
        label: &'a str,
        value: String,
        accent: Color,
        p: SignalPalette,
    ) -> Element<'a, Message> {
        container(
            column![
                text(label).size(9).color(p.on_surface_variant),
                text(value).size(22).color(accent),
            ]
            .spacing(6),
        )
        .width(Length::FillPortion(1))
        .padding([14, 16])
        .style(move |_| stat_card_style(p))
        .into()
    }

    fn playlist_controls(
        &self,
        tracks: Vec<Track>,
        p: SignalPalette,
    ) -> Element<'static, Message> {
        let enabled = !tracks.is_empty();
        let play_msg = enabled.then(|| Message::PlayFromList(tracks.clone(), 0));
        let shuffle_msg = enabled.then(|| Message::ShuffleList(tracks));
        row![
            button(icon_text(UiIcon::Play, "Play all", 12.0, p.on_primary))
                .padding([7, 14])
                .style(primary_button_style(p, 9.0))
                .on_press_maybe(play_msg),
            button(icon_text(UiIcon::Shuffle, "Shuffle", 12.0, p.on_surface))
                .padding([7, 12])
                .style(secondary_button_style(p, false))
                .on_press_maybe(shuffle_msg),
            button(ui_icon(UiIcon::Previous, 14.0, p.on_surface))
                .padding([7, 9])
                .style(secondary_button_style(p, false))
                .on_press_maybe(enabled.then_some(Message::SkipPrev)),
            button(ui_icon(UiIcon::Next, 14.0, p.on_surface))
                .padding([7, 9])
                .style(secondary_button_style(p, false))
                .on_press_maybe(enabled.then_some(Message::SkipNext)),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
    }

    fn track_row(
        &self,
        track: &Track,
        queue_list: Vec<Track>,
        index: usize,
        p: SignalPalette,
    ) -> Element<'_, Message> {
        let is_current = self.current_track.as_ref().map(|t| t.id.as_str()) == Some(&track.id);
        let is_favorite = self.favorites.iter().any(|f| f.id == track.id);
        container(
            row![
                self.artwork_box(track.thumbnail.as_deref(), 40.0, p),
                column![
                    text(track.title.clone())
                        .size(13)
                        .color(if is_current { p.primary } else { p.on_surface }),
                    text(format!(
                        "{} · {}",
                        track.artist,
                        track.album.as_deref().unwrap_or(match track.source.as_str() {
                            "youtube" => "YouTube Music",
                            "podcast" => "Podcast",
                            "spotify" => "Spotify",
                            _ => "Local file",
                        })
                    ))
                    .size(11)
                    .color(p.on_surface_variant),
                ]
                .spacing(2)
                .width(Length::Fill),
                text(format_time(track.duration as f32))
                    .size(11)
                    .color(p.on_surface_variant),
                button(ui_icon(
                    if is_current && self.is_playing {
                        UiIcon::Pause
                    } else {
                        UiIcon::Play
                    },
                    13.0,
                    if is_current { p.on_primary } else { p.on_surface },
                ))
                .padding([6, 10])
                .style(if is_current {
                    primary_button_style_boxed(p, 8.0)
                } else {
                    secondary_button_style_boxed(p, false)
                })
                .on_press(Message::PlayFromList(queue_list, index)),
                button(ui_icon(
                    if is_favorite {
                        UiIcon::HeartFilled
                    } else {
                        UiIcon::Heart
                    },
                    15.0,
                    if is_favorite {
                        p.primary
                    } else {
                        p.on_surface_variant
                    },
                ))
                .padding([5, 8])
                .style(ghost_button_style(p, false))
                .on_press(Message::ToggleFavorite(track.clone())),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([8, 12])
        .style(move |_| container::Style {
            background: Some(Background::Color(if is_current {
                with_alpha(p.primary, 0.08)
            } else {
                p.surface_container
            })),
            border: Border {
                color: if is_current {
                    with_alpha(p.primary, 0.35)
                } else {
                    with_alpha(p.outline_variant, 0.45)
                },
                width: 1.0,
                radius: border::Radius::from(12.0),
            },
            ..container::Style::default()
        })
        .into()
    }

    fn player_bar(&self, p: SignalPalette) -> Element<'_, Message> {
        let Some(track) = &self.current_track else {
            return container(text("")).into();
        };
        let duration = (track.duration as f32).max(1.0);
        let is_fav = self.favorites.iter().any(|f| f.id == track.id);

        let seek_bar = slider(
            0.0..=duration,
            self.playback_position.min(duration),
            Message::SeekChanged,
        )
        .style(slider_style(p, true));

        let track_btn = button(
            row![
                self.artwork_box(track.thumbnail.as_deref(), 42.0, p),
                column![
                    text(limit_chars(&track.title, 34)).size(13).color(p.on_surface),
                    text(limit_chars(&track.artist, 34))
                        .size(11)
                        .color(p.on_surface_variant),
                ]
                .spacing(2),
                ui_icon(
                    if self.show_now_playing {
                        UiIcon::ChevronDown
                    } else {
                        UiIcon::ChevronUp
                    },
                    14.0,
                    p.on_surface_variant,
                ),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .padding([4, 6])
        .style(ghost_button_style(p, false))
        .on_press(Message::ToggleNowPlaying);

        let controls = row![
            button(ui_icon(UiIcon::Previous, 16.0, p.on_surface))
                .padding([8, 10])
                .style(ghost_button_style(p, false))
                .on_press(Message::SkipPrev),
            button(ui_icon(
                if self.is_playing {
                    UiIcon::Pause
                } else {
                    UiIcon::Play
                },
                17.0,
                p.on_primary,
            ))
            .width(Length::Fixed(40.0))
            .height(Length::Fixed(40.0))
            .style(primary_button_style(p, 999.0))
            .on_press(Message::TogglePlayback),
            button(ui_icon(UiIcon::Next, 16.0, p.on_surface))
                .padding([8, 10])
                .style(ghost_button_style(p, false))
                .on_press(Message::SkipNext),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        let bar = row![
            container(track_btn).width(Length::FillPortion(2)),
            controls,
            row![
                horizontal_space(),
                button(ui_icon(
                    if is_fav {
                        UiIcon::HeartFilled
                    } else {
                        UiIcon::Heart
                    },
                    16.0,
                    if is_fav {
                        p.primary
                    } else {
                        p.on_surface_variant
                    },
                ))
                .padding([6, 8])
                .style(ghost_button_style(p, false))
                .on_press(Message::ToggleFavorite(track.clone())),
                text(format!(
                    "{} / {}",
                    format_time(self.playback_position),
                    format_time(track.duration as f32)
                ))
                .size(11)
                .color(p.on_surface_variant),
                text("VOL").size(9).color(p.on_surface_variant),
                slider(0.0..=1.0, self.volume, Message::VolumeChanged)
                    .step(0.01_f32)
                    .width(Length::Fixed(92.0))
                    .style(slider_style(p, false)),
            ]
            .spacing(10)
            .align_y(Alignment::Center)
            .width(Length::FillPortion(2)),
        ]
        .spacing(14)
        .align_y(Alignment::Center)
        .padding([10, 18]);

        container(column![seek_bar, bar].spacing(0))
            .width(Length::Fill)
            .style(move |_| player_bar_style(p))
            .into()
    }

    fn now_playing_view(&self, p: SignalPalette) -> Element<'_, Message> {
        let Some(track) = &self.current_track else {
            return container(text("")).into();
        };

        let left = column![
            self.artwork_box(track.thumbnail.as_deref(), 260.0, p),
            text(track.title.clone()).size(22).color(p.on_surface),
            text(track.artist.clone()).size(14).color(p.on_surface_variant),
            text(track.album.as_deref().unwrap_or("Single").to_string())
                .size(12)
                .color(with_alpha(p.on_surface_variant, 0.8)),
        ]
        .spacing(10)
        .align_x(Alignment::Center)
        .width(Length::FillPortion(2));

        let showing_translation =
            self.show_translated_lyrics && !self.translated_lines.is_empty();
        let mut lyrics_header = row![
            text(if showing_translation {
                format!(
                    "TRANSLATED LYRICS · {}",
                    self.translated_language
                        .as_deref()
                        .unwrap_or("AI")
                        .to_uppercase()
                )
            } else {
                "SYNCED LYRICS".to_string()
            })
            .size(10)
            .color(p.primary),
            horizontal_space(),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if !self.translated_lines.is_empty() {
            lyrics_header = lyrics_header.push(
                button(
                    text(if self.show_translated_lyrics {
                        "Original"
                    } else {
                        "Translation"
                    })
                    .size(10),
                )
                .padding([4, 10])
                .style(secondary_button_style(p, self.show_translated_lyrics))
                .on_press(Message::ToggleTranslatedLyrics),
            );
        }
        if self.lyrics.is_some() {
            lyrics_header = lyrics_header.push(
                button(
                    text(if self.lyrics_translating {
                        "Translating..."
                    } else {
                        "Translate with AI"
                    })
                    .size(10),
                )
                .padding([4, 10])
                .style(secondary_button_style(p, false))
                .on_press_maybe(if !self.lyrics_translating {
                    Some(Message::TranslateLyrics)
                } else {
                    None
                }),
            );
        }
        let mut lyrics_col = column![lyrics_header].spacing(10);

        if let Some(lyrics) = &self.lyrics {
            let synced = lyrics["synced"].as_array().cloned().unwrap_or_default();
            if synced.is_empty() {
                let original_plain = lyrics["plain"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("No lyrics found for this track.");
                let plain = if showing_translation {
                    self.translated_lines.join("\n")
                } else {
                    original_plain.to_string()
                };
                lyrics_col = lyrics_col.push(text(plain).size(14).color(p.on_surface_variant));
            } else {
                let active = current_lyric_index(&synced, self.playback_position);
                for (i, line) in synced.iter().enumerate() {
                    let ts = line["time"].as_f64().unwrap_or(0.0) as f32;
                    let original = line["text"].as_str().unwrap_or_default();
                    let txt = if showing_translation {
                        self.translated_lines
                            .get(i)
                            .cloned()
                            .unwrap_or_else(|| original.to_string())
                    } else {
                        original.to_string()
                    };
                    let is_active = Some(i) == active;
                    lyrics_col = lyrics_col.push(
                        button(
                            text(txt)
                                .size(if is_active { 20 } else { 15 })
                                .color(if is_active {
                                    p.primary
                                } else {
                                    p.on_surface_variant
                                }),
                        )
                        .width(Length::Fill)
                        .padding([4, 8])
                        .style(ghost_button_style(p, is_active))
                        .on_press(Message::SeekChanged(ts)),
                    );
                }
            }
        } else {
            lyrics_col = lyrics_col.push(
                text(if self.lyrics_loading {
                    "Looking up lyrics via LRCLIB…"
                } else {
                    "Lyrics unavailable for this track."
                })
                .size(14)
                .color(p.on_surface_variant),
            );
        }

        let right = scrollable(lyrics_col.padding([8, 4]))
            .style(scrollable_style(p))
            .width(Length::FillPortion(3))
            .height(Length::Fill);

        container(
            column![
                row![
                    text("NOW PLAYING").size(10).color(p.primary),
                    horizontal_space(),
                    button(icon_text(UiIcon::Close, "Close", 12.0, p.on_surface))
                        .padding([6, 14])
                        .style(secondary_button_style(p, false))
                        .on_press(Message::ToggleNowPlaying),
                ]
                .align_y(Alignment::Center),
                row![left, right].spacing(32).height(Length::Fill),
            ]
            .spacing(20)
            .padding([24, 32])
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| hero_style(p))
        .into()
    }
}

// Helper wrappers for conditional `button::Style` closures sharing a concrete return type.
fn primary_button_style_boxed(
    p: SignalPalette,
    radius: f32,
) -> Box<dyn Fn(&Theme, button::Status) -> button::Style> {
    Box::new(primary_button_style(p, radius))
}

fn secondary_button_style_boxed(
    p: SignalPalette,
    active: bool,
) -> Box<dyn Fn(&Theme, button::Status) -> button::Style> {
    Box::new(secondary_button_style(p, active))
}

fn ghost_button_style_boxed(
    p: SignalPalette,
) -> Box<dyn Fn(&Theme, button::Status) -> button::Style> {
    Box::new(ghost_button_style(p, false))
}

fn swatch_dot<'a>(color: Color) -> Element<'a, Message> {
    container(text(""))
        .width(Length::Fixed(18.0))
        .height(Length::Fixed(18.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(color)),
            border: Border {
                color: rgba(255, 255, 255, 0.2),
                width: 1.0,
                radius: border::Radius::from(999.0),
            },
            ..container::Style::default()
        })
        .into()
}

// ============================================================================
// Utilities & Data Helpers
// ============================================================================

fn format_time(seconds: f32) -> String {
    let seconds = seconds.max(0.0) as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn format_duration_short(seconds: f64) -> String {
    if seconds < 60.0 {
        format!("{}s", seconds.round() as u64)
    } else if seconds < 3600.0 {
        format!("{}m", (seconds / 60.0).round() as u64)
    } else {
        format!("{:.1}h", seconds / 3600.0)
    }
}

fn limit_chars(value: &str, max: usize) -> String {
    let mut chars = value.chars();
    let collected: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        format!("{collected}…")
    } else {
        collected
    }
}

fn open_url(url: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .creation_flags(0x0800_0000)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(url)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn resource_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."))
}

async fn resolve_youtube_audio(video_id: &str, resource_dir: &std::path::Path) -> Result<Vec<u8>, String> {
    let resolved = ytmusic::stream_url(&Value::String(video_id.to_string()), resource_dir).await?;
    fetch_resolved_audio(&resolved, Some(video_id), resource_dir).await
}

async fn fetch_resolved_audio(
    resolved: &Value,
    video_id: Option<&str>,
    resource_dir: &std::path::Path,
) -> Result<Vec<u8>, String> {
    let url = resolved["url"]
        .as_str()
        .filter(|url| url.starts_with("https://") || url.starts_with("http://"))
        .ok_or_else(|| "YouTube Music did not return a playable stream URL.".to_string())?;
    let user_agent = resolved["user_agent"].as_str();
    match fetch_audio_bytes(url, user_agent).await {
        Ok(bytes) => Ok(bytes),
        Err(error) => {
            let Some(video_id) = video_id.filter(|id| id.len() == 11) else {
                return Err(error);
            };
            match ytmusic::download_audio(&Value::String(video_id.to_string()), resource_dir).await {
                Ok(bytes) => Ok(bytes),
                Err(fallback) => Err(format!("{error} (yt-dlp fallback: {fallback})")),
            }
        }
    }
}

async fn fetch_audio_bytes(url: &str, user_agent: Option<&str>) -> Result<Vec<u8>, String> {
    const MAX_STREAM_BYTES: usize = 512 * 1024 * 1024;
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(180))
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
        .map_err(|error| format!("Could not create audio stream client: {error}"))?;
    let mut request = client
        .get(url)
        .header("Referer", "https://www.youtube.com/")
        .header(
            reqwest::header::USER_AGENT,
            user_agent.unwrap_or(concat!("TuneRust/", env!("CARGO_PKG_VERSION"))),
        );
    if user_agent.is_some() {
        request = request.header(reqwest::header::RANGE, "bytes=0-");
    }
    let mut response = request
        .send()
        .await
        .map_err(|error| format!("Could not open the audio stream: {error}"))?;
    if !response.status().is_success() {
        return Err(format!("Audio stream returned HTTP {}.", response.status()));
    }
    if response
        .content_length()
        .is_some_and(|length| length as usize > MAX_STREAM_BYTES)
    {
        return Err("Audio stream is too large to play.".to_string());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| format!("Could not read the audio stream: {error}"))?
    {
        if bytes.len() + chunk.len() > MAX_STREAM_BYTES {
            return Err("Audio stream is too large to play.".to_string());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

async fn fetch_artwork_bytes(url: &str) -> Option<Vec<u8>> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .ok()?;
    let resp = client.get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.bytes().await.ok().map(|b| b.to_vec())
}

fn data_file() -> PathBuf {
    crate::app_data_root().join("library-data.json")
}

fn decode_array<T: DeserializeOwned>(value: Value, label: &str) -> Result<Vec<T>, String> {
    serde_json::from_value(value)
        .map_err(|error| format!("Could not load {label} from library data: {error}"))
}

fn string_array(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn parse_home_shelves(value: &Value) -> Vec<HomeShelf> {
    let Some(shelves) = value.as_array() else {
        return Vec::new();
    };
    shelves
        .iter()
        .filter_map(|shelf| {
            let title = shelf["title"].as_str()?.to_string();
            let items = shelf["items"]
                .as_array()?
                .iter()
                .filter_map(|item| {
                    let kind = item["kind"].as_str().unwrap_or("song");
                    collection_from_value(item, kind)
                })
                .collect::<Vec<_>>();
            if items.is_empty() {
                None
            } else {
                Some(HomeShelf { title, items })
            }
        })
        .collect()
}

fn collection_from_value(item: &Value, default_kind: &str) -> Option<CollectionItem> {
    let id = item["id"].as_str()?.to_string();
    let title = item["title"].as_str().unwrap_or("Untitled").to_string();
    let subtitle = item["subtitle"]
        .as_str()
        .or_else(|| item["artist"].as_str())
        .unwrap_or_default()
        .to_string();
    let thumbnail = item["thumbnail"].as_str().unwrap_or_default().to_string();
    let kind = item["kind"].as_str().unwrap_or(default_kind).to_string();
    Some(CollectionItem {
        id,
        title,
        subtitle,
        thumbnail,
        kind,
    })
}

fn track_from_yt(item: &Value) -> Option<Track> {
    let id = item["id"].as_str()?.to_string();
    Some(Track {
        id,
        title: item["title"].as_str().unwrap_or("Unknown").to_string(),
        artist: item["artist"].as_str().unwrap_or("Unknown").to_string(),
        album: item["album"].as_str().map(str::to_string),
        thumbnail: item["thumbnail"].as_str().map(str::to_string),
        duration: item["duration"].as_f64().unwrap_or(0.0),
        source: "youtube".to_string(),
        path: None,
        stream_url: None,
    })
}

fn podcast_track(episode: &Value, show: &Value) -> Option<Track> {
    let audio_url = episode["audioUrl"]
        .as_str()
        .filter(|url| url.starts_with("https://") || url.starts_with("http://"))?
        .to_string();
    let title = episode["title"]
        .as_str()
        .filter(|title| !title.trim().is_empty())
        .unwrap_or("Untitled episode")
        .to_string();
    let show_title = episode["showTitle"]
        .as_str()
        .filter(|title| !title.trim().is_empty())
        .or_else(|| show["title"].as_str())
        .unwrap_or("Podcast")
        .to_string();
    let thumbnail = episode["thumbnail"]
        .as_str()
        .filter(|url| !url.trim().is_empty())
        .or_else(|| show["artwork"].as_str())
        .map(str::to_string);
    let id = episode["id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("podcast:{audio_url}"));
    Some(Track {
        id,
        title,
        artist: show_title,
        album: show["author"].as_str().map(str::to_string),
        thumbnail,
        duration: episode["duration"].as_f64().unwrap_or(0.0),
        source: "podcast".to_string(),
        path: None,
        stream_url: Some(audio_url),
    })
}

fn scan_directories(directories: Vec<String>) -> ScanOutcome {
    let mut tracks = Vec::new();
    let mut errors = Vec::new();
    for directory in directories {
        match library::scan(&json!(directory)) {
            Ok(scanned) => match scanned.as_array() {
                Some(items) => {
                    for item in items {
                        match track_from_metadata(item) {
                            Ok(track) => tracks.push(track),
                            Err(error) => errors.push(error),
                        }
                    }
                }
                None => errors.push(format!(
                    "Library scanner returned invalid data for {directory}"
                )),
            },
            Err(error) => errors.push(error),
        }
    }
    ScanOutcome { tracks, errors }
}

fn track_from_metadata(metadata: &Value) -> Result<Track, String> {
    let path = metadata["path"]
        .as_str()
        .ok_or_else(|| "Scanned track metadata is missing its path".to_string())?
        .to_string();
    Ok(Track {
        id: path.clone(),
        title: metadata["title"]
            .as_str()
            .unwrap_or("Unknown Track")
            .to_string(),
        artist: metadata["artist"]
            .as_str()
            .unwrap_or("Unknown Artist")
            .to_string(),
        album: metadata["album"].as_str().map(str::to_string),
        thumbnail: metadata["thumbnail"].as_str().map(str::to_string),
        duration: metadata["duration"].as_f64().unwrap_or_default(),
        source: "local".to_string(),
        path: Some(path),
        stream_url: None,
    })
}

fn current_lyric_index(lines: &[Value], position: f32) -> Option<usize> {
    lines
        .iter()
        .enumerate()
        .take_while(|(_, line)| line["time"].as_f64().unwrap_or_default() <= position as f64)
        .map(|(index, _)| index)
        .last()
}

// Howard Hinnant civil-date conversion (zero-dependency calendar math for Recap).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (y + i64::from(m <= 2), m as u32, d as u32)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = m as u64;
    let d = d as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

fn month_name(month: u32) -> &'static str {
    match month {
        1 => "January",
        2 => "February",
        3 => "March",
        4 => "April",
        5 => "May",
        6 => "June",
        7 => "July",
        8 => "August",
        9 => "September",
        10 => "October",
        11 => "November",
        12 => "December",
        _ => "Unknown",
    }
}

fn recap_period_range(period: RecapPeriod, offset: i32) -> (i64, i64, String) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let (year, month, _) = civil_from_days(secs.div_euclid(86_400));
    match period {
        RecapPeriod::Year => {
            let y = year + i64::from(offset);
            let start = days_from_civil(y, 1, 1) * 86_400_000;
            let end = days_from_civil(y + 1, 1, 1) * 86_400_000;
            (start, end, y.to_string())
        }
        RecapPeriod::Month => {
            let total_months = year * 12 + (month as i64 - 1) + i64::from(offset);
            let y = total_months.div_euclid(12);
            let m = total_months.rem_euclid(12) as u32 + 1;
            let next_total = total_months + 1;
            let ny = next_total.div_euclid(12);
            let nm = next_total.rem_euclid(12) as u32 + 1;
            let start = days_from_civil(y, m, 1) * 86_400_000;
            let end = days_from_civil(ny, nm, 1) * 86_400_000;
            (start, end, format!("{} {y}", month_name(m)))
        }
    }
}

pub fn run() {
    let window_icon =
        iced::window::icon::from_file_data(include_bytes!("../icons/128x128@2x.png"), None).ok();
    let app = application("TuneRust", App::update, App::view)
        .theme(|state: &App| state.palette().iced_theme(state.theme_mode))
        .subscription(App::subscription)
        .window(iced::window::Settings {
            size: iced::Size::new(1280.0, 800.0),
            icon: window_icon,
            ..Default::default()
        });
    if let Err(error) = app.run_with(App::new) {
        eprintln!("TuneRust failed to start: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::{
        civil_from_days, current_lyric_index, days_from_civil, track_from_metadata, Page,
        SignalPalette, ThemeMode,
    };
    use serde_json::json;

    #[test]
    fn scanned_audio_metadata_becomes_a_local_track() {
        let track = track_from_metadata(&json!({
            "path": "C:\\Music\\song.flac",
            "title": "Song",
            "artist": "Artist",
            "album": "Album",
            "duration": 120.5
        }))
        .unwrap();
        assert_eq!(track.id, "C:\\Music\\song.flac");
        assert_eq!(track.source, "local");
        assert_eq!(track.duration, 120.5);
    }

    #[test]
    fn navigation_has_all_primary_pages() {
        assert_eq!(Page::ALL.len(), 8);
        assert_eq!(Page::Library.label(), "Library");
        assert_eq!(Page::Recap.label(), "Recap");
    }

    #[test]
    fn synced_lyrics_highlight_the_latest_elapsed_line() {
        let lines = vec![
            json!({"time": 1.0, "text": "first"}),
            json!({"time": 4.5, "text": "second"}),
        ];

        assert_eq!(current_lyric_index(&lines, 4.4), Some(0));
        assert_eq!(current_lyric_index(&lines, 4.5), Some(1));
    }

    #[test]
    fn theme_modes_round_trip_and_differentiate_amoled() {
        assert_eq!(ThemeMode::from_str("amoled"), ThemeMode::Amoled);
        assert_eq!(ThemeMode::from_str("light"), ThemeMode::Light);
        assert_eq!(ThemeMode::from_str("unknown"), ThemeMode::Dark);
        assert_ne!(
            SignalPalette::for_mode(ThemeMode::Dark).surface,
            SignalPalette::for_mode(ThemeMode::Amoled).surface
        );
    }

    #[test]
    fn civil_date_round_trips_leap_years() {
        let days = days_from_civil(2024, 2, 29);
        assert_eq!(civil_from_days(days), (2024, 2, 29));
        let days = days_from_civil(2026, 12, 25);
        assert_eq!(civil_from_days(days), (2026, 12, 25));
    }
}
