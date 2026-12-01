use super::draw::{white, Anchor, Painter, WHITE};
use super::spring;
use super::views::{Action, Region};
use crate::motion;
use crate::prefs::tr;
use azr_core::notch::state::{motion as n_motion, Tab};
use azr_core::symbols::Sym;
use windows::Foundation::{IReference, PropertyValue, TimeSpan};
use windows::UI::Color;
use windows::UI::Composition::{
    AnimationDelayBehavior, CompositionEasingFunction, CompositionObject,
    CompositionRoundedRectangleGeometry, Compositor, ContainerVisual, SpriteVisual, Visual,
};
use windows_core::{Interface, HSTRING};
use windows_numerics::{Vector2, Vector3};

const INK: [u8; 3] = [22, 22, 24];
const GREEN: [u8; 3] = [48, 209, 88];
const BG_DARK: Color = Color {
    A: 230,
    R: 18,
    G: 18,
    B: 22,
};

fn tab_idx(t: Tab) -> usize {
    match t {
        Tab::Play => 0,
        Tab::Shelf => 1,
        Tab::Timer => 2,
        Tab::Tasks => 3,
        Tab::Notif => 4,
    }
}

fn ts(ms: u32) -> TimeSpan {
    TimeSpan {
        Duration: ms as i64 * 10_000,
    }
}

#[allow(clippy::too_many_arguments)]
fn key_scalar(
    comp: &Compositor,
    obj: &impl Interface,
    prop: &str,
    from: Option<f32>,
    to: f32,
    ms: u32,
    delay_ms: u32,
    linear: bool,
) {
    let go = || -> windows_core::Result<()> {
        let ease: CompositionEasingFunction = if linear {
            comp.CreateLinearEasingFunction()?.cast()?
        } else {
            motion::ease(comp)?
        };
        let a = comp.CreateScalarKeyFrameAnimation()?;
        if let Some(f) = from {
            a.InsertKeyFrame(0.0, f)?;
        }
        a.InsertKeyFrameWithEasingFunction(1.0, to, &ease)?;
        a.SetDuration(ts(ms))?;
        if delay_ms > 0 {
            a.SetDelayTime(ts(delay_ms))?;
            a.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
        }
        obj.cast::<CompositionObject>()?
            .StartAnimation(&HSTRING::from(prop), &a)
    };
    let _ = go();
}

fn stop_prop(obj: &impl Interface, prop: &str) {
    if let Ok(o) = obj.cast::<CompositionObject>() {
        let _ = o.StopAnimation(&HSTRING::from(prop));
    }
}

fn spring_val(
    comp: &Compositor,
    obj: &impl Interface,
    prop: &str,
    to: f32,
    ratio: f32,
    period_ms: u32,
) {
    if let Ok(o) = obj.cast::<CompositionObject>() {
        let _ = || -> windows_core::Result<()> {
            let a = comp.CreateSpringScalarAnimation()?;
            a.SetDampingRatio(ratio)?;
            a.SetPeriod(ts(period_ms))?;
            a.SetFinalValue(&PropertyValue::CreateSingle(to)?.cast::<IReference<f32>>()?)?;
            o.StartAnimation(&HSTRING::from(prop), &a)
        }();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LabelMode {
    Inactive,
    Active,
    Dragged,
}

struct TabItem {
    tab: Tab,
    w: f32,
    slot_x: f32,
    outer: ContainerVisual,
    hover: ContainerVisual,
    hold_fill: SpriteVisual,
    drag_pill: SpriteVisual,
    label_light: Option<SpriteVisual>,
    label_dark: Option<SpriteVisual>,
    unread_dot: Option<SpriteVisual>,
    label_mode: LabelMode,
    dot_shown: bool,
}

pub struct HeaderVis {
    comp: Compositor,
    pub x0: f32,
    pub w: f32,
    track_x: f32,
    track_w: f32,
    cy: f32,
    bh: f32,
    pad: f32,
    pill_y: f32,
    pill_h: f32,
    drag_frame: ContainerVisual,
    active_pill: SpriteVisual,
    active_pill_geo: CompositionRoundedRectangleGeometry,
    pill_x: f32,
    pill_w: f32,
    pill_visible: bool,
    tabs_layer: ContainerVisual,
    items: [TabItem; 5],
    gear_vis: ContainerVisual,
    gear_rect: (f32, f32, f32, f32),
    battery_layer: ContainerVisual,
    battery_anchor_x: f32,
    battery_y: f32,
    last_battery: Option<(u8, bool)>,
    dragging: Option<Tab>,
    holding: Option<Tab>,
}

impl HeaderVis {
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        p: &mut Painter,
        parent: &ContainerVisual,
        x0: f32,
        w: f32,
        cur: Tab,
        order: &[Tab; 5],
        unread: usize,
        battery: Option<(u8, bool)>,
    ) -> Option<Self> {
        let comp = p.comp.clone();
        let (cy, bh, pad) = (p.px(25.0), p.px(26.0), p.px(3.0));
        let pill_h = bh - 2.0 * pad;
        let pill_r = pill_h / 2.0;
        let pill_y = cy - bh / 2.0 + pad;
        let track_x = x0 + p.px(16.0);
        let accent = crate::prefs::accent();
        let accent_pill = Color {
            A: 245,
            R: accent[0],
            G: accent[1],
            B: accent[2],
        };

        let widths_by_tab =
            Tab::ALL.map(|t| (p.measure(tr(t.title()), 12.5, 600) + p.px(24.0)).max(p.px(52.0)));
        let total_tabs_w: f32 = widths_by_tab.iter().sum();
        let track_w = total_tabs_w + 2.0 * pad;

        let drag_frame = comp.CreateContainerVisual().ok()?;
        let _ = drag_frame.SetOpacity(0.0);
        let b = p.px(1.5);
        p.rect(
            &drag_frame,
            track_x - b,
            cy - bh / 2.0 - b,
            track_w + 2.0 * b,
            bh + 2.0 * b,
            (bh + 2.0 * b) / 2.0,
            Color {
                A: 150,
                R: accent[0],
                G: accent[1],
                B: accent[2],
            },
        );
        p.rect(
            &drag_frame,
            track_x,
            cy - bh / 2.0,
            track_w,
            bh,
            bh / 2.0,
            BG_DARK,
        );
        parent.Children().ok()?.InsertAtTop(&drag_frame).ok()?;

        p.rect(
            parent,
            track_x,
            cy - bh / 2.0,
            track_w,
            bh,
            bh / 2.0,
            white(26),
        );

        let mut slot_x_by_tab = [0.0f32; 5];
        let mut sx = track_x + pad;
        for &t in order {
            let ti = tab_idx(t);
            slot_x_by_tab[ti] = sx;
            sx += widths_by_tab[ti];
        }

        let cur_idx = tab_idx(cur);
        let init_x = slot_x_by_tab[cur_idx];
        let init_w = widths_by_tab[cur_idx];
        let active_pill_geo = comp.CreateRoundedRectangleGeometry().ok()?;
        let _ = active_pill_geo.SetSize(Vector2 {
            X: init_w,
            Y: pill_h,
        });
        let _ = active_pill_geo.SetCornerRadius(Vector2 {
            X: pill_r,
            Y: pill_r,
        });
        let active_clip = comp.CreateGeometricClip().ok()?;
        let _ = active_clip.SetGeometry(&active_pill_geo);
        let active_pill = comp.CreateSpriteVisual().ok()?;
        let _ = active_pill.SetSize(Vector2 {
            X: init_w,
            Y: pill_h,
        });
        let _ = active_pill.SetOffset(Vector3 {
            X: init_x,
            Y: pill_y,
            Z: 0.0,
        });
        let _ = active_pill.SetBrush(&comp.CreateColorBrushWithColor(white(236)).ok()?);
        let _ = active_pill.SetClip(&active_clip);
        parent.Children().ok()?.InsertAtTop(&active_pill).ok()?;

        let tabs_layer = comp.CreateContainerVisual().ok()?;
        parent.Children().ok()?.InsertAtTop(&tabs_layer).ok()?;

        let th = p.px(12.5) * 1.3;
        let mut built: Vec<TabItem> = Vec::with_capacity(5);
        for t in Tab::ALL {
            let ti = tab_idx(t);
            let tw = widths_by_tab[ti];
            let slot_x = slot_x_by_tab[ti];
            let on = t == cur;

            let outer = comp.CreateContainerVisual().ok()?;
            let _ = outer.SetOffset(Vector3 {
                X: slot_x,
                Y: 0.0,
                Z: 0.0,
            });
            let _ = outer.SetCenterPoint(Vector3 {
                X: tw / 2.0,
                Y: cy,
                Z: 0.0,
            });
            tabs_layer.Children().ok()?.InsertAtTop(&outer).ok()?;

            let hover = comp.CreateContainerVisual().ok()?;
            let _ = hover.SetCenterPoint(Vector3 {
                X: tw / 2.0,
                Y: cy,
                Z: 0.0,
            });
            outer.Children().ok()?.InsertAtTop(&hover).ok()?;

            let hold_wrap = comp.CreateContainerVisual().ok()?;
            let _ = hold_wrap.SetOffset(Vector3 {
                X: 0.0,
                Y: pill_y,
                Z: 0.0,
            });
            let _ = hold_wrap.SetSize(Vector2 { X: tw, Y: pill_h });
            if let Ok(cl) = super::draw::clip(&comp, tw, pill_h, pill_r) {
                let _ = hold_wrap.SetClip(&cl);
            }
            let hold_fill = comp.CreateSpriteVisual().ok()?;
            let _ = hold_fill.SetSize(Vector2 { X: tw, Y: pill_h });
            let _ = hold_fill.SetCenterPoint(Vector3 {
                X: 0.0,
                Y: pill_h / 2.0,
                Z: 0.0,
            });
            let _ = hold_fill.SetScale(Vector3 {
                X: 0.0,
                Y: 1.0,
                Z: 1.0,
            });
            let _ = hold_fill.SetOpacity(0.0);
            let _ = hold_fill.SetBrush(
                &comp
                    .CreateColorBrushWithColor(Color {
                        A: 78,
                        R: accent[0],
                        G: accent[1],
                        B: accent[2],
                    })
                    .ok()?,
            );
            let _ = hold_wrap.Children().and_then(|k| k.InsertAtTop(&hold_fill));
            let _ = hover.Children().and_then(|k| k.InsertAtTop(&hold_wrap));

            let drag_pill = p.rect(&hover, 0.0, pill_y, tw, pill_h, pill_r, accent_pill)?;
            let _ = drag_pill.SetOpacity(0.0);

            let label_light = p
                .text_v(
                    &hover,
                    tr(t.title()),
                    tw / 2.0,
                    cy - th / 2.0,
                    12.5,
                    600,
                    WHITE,
                    if on { 0.0 } else { 0.78 },
                    Anchor::Center,
                    tw,
                )
                .1;
            let label_dark = p
                .text_v(
                    &hover,
                    tr(t.title()),
                    tw / 2.0,
                    cy - th / 2.0,
                    12.5,
                    600,
                    INK,
                    if on { 1.0 } else { 0.0 },
                    Anchor::Center,
                    tw,
                )
                .1;

            let show_dot = t == Tab::Notif && unread > 0 && !on;
            let unread_dot = if t == Tab::Notif {
                let dot = p.px(4.5);
                let v = p.rect(
                    &hover,
                    tw - p.px(9.5),
                    cy - p.px(7.0),
                    dot,
                    dot,
                    dot / 2.0,
                    Color {
                        A: 255,
                        R: accent[0],
                        G: accent[1],
                        B: accent[2],
                    },
                );
                if let Some(dvis) = &v {
                    let _ = dvis.SetOpacity(if show_dot { 1.0 } else { 0.0 });
                }
                v
            } else {
                None
            };

            built.push(TabItem {
                tab: t,
                w: tw,
                slot_x,
                outer,
                hover,
                hold_fill,
                drag_pill,
                label_light,
                label_dark,
                unread_dot,
                label_mode: if on {
                    LabelMode::Active
                } else {
                    LabelMode::Inactive
                },
                dot_shown: show_dot,
            });
        }

        let items: [TabItem; 5] = built.try_into().ok()?;

        let gx = x0 + w - p.px(28.0);
        let gear_vis = comp.CreateContainerVisual().ok()?;
        let _ = gear_vis.SetCenterPoint(Vector3 {
            X: gx,
            Y: cy,
            Z: 0.0,
        });
        p.sym(&gear_vis, Sym::Gear, gx, cy, 16.0, WHITE, 0.7);
        parent.Children().ok()?.InsertAtTop(&gear_vis).ok()?;
        let gear_rect = (gx - p.px(16.0), cy - p.px(15.0), p.px(32.0), p.px(30.0));

        let battery_layer = comp.CreateContainerVisual().ok()?;
        parent.Children().ok()?.InsertAtTop(&battery_layer).ok()?;
        let battery_anchor_x = gx - p.px(18.0);
        let battery_y = cy - th / 2.0;

        let mut hv = Self {
            comp,
            x0,
            w,
            track_x,
            track_w,
            cy,
            bh,
            pad,
            pill_y,
            pill_h,
            drag_frame,
            active_pill,
            active_pill_geo,
            pill_x: init_x,
            pill_w: init_w,
            pill_visible: true,
            tabs_layer,
            items,
            gear_vis,
            gear_rect,
            battery_layer,
            battery_anchor_x,
            battery_y,
            last_battery: None,
            dragging: None,
            holding: None,
        };
        hv.paint_battery(p, battery);
        Some(hv)
    }

    pub fn matches(&self, x0: f32, w: f32) -> bool {
        (self.x0 - x0).abs() < 0.5 && (self.w - w).abs() < 0.5
    }

    fn paint_battery(&mut self, p: &mut Painter, battery: Option<(u8, bool)>) {
        if let Ok(kids) = self.battery_layer.Children() {
            let _ = kids.RemoveAll();
        }
        if let Some((pct, charging)) = battery {
            let label = if charging {
                format!("\u{26A1}{pct}%")
            } else {
                format!("{pct}%")
            };
            p.text(
                &self.battery_layer,
                &label,
                self.battery_anchor_x,
                self.battery_y,
                12.5,
                600,
                if charging { GREEN } else { WHITE },
                0.82,
                Anchor::Right,
                p.px(80.0),
            );
        }
        self.last_battery = battery;
    }

    fn apply_tab_labels(&mut self, cur: Tab, unread: usize, animate: bool) {
        for item in &mut self.items {
            let mode = if self.dragging == Some(item.tab) {
                LabelMode::Dragged
            } else if item.tab == cur {
                LabelMode::Active
            } else {
                LabelMode::Inactive
            };
            if mode != item.label_mode {
                let (light_to, dark_to) = match mode {
                    LabelMode::Dragged => (1.0, 0.0),
                    LabelMode::Active => (0.0, 1.0),
                    LabelMode::Inactive => (0.78, 0.0),
                };
                if animate {
                    if let Some(v) = &item.label_light {
                        key_scalar(&self.comp, v, "Opacity", None, light_to, 110, 0, false);
                    }
                    if let Some(v) = &item.label_dark {
                        key_scalar(&self.comp, v, "Opacity", None, dark_to, 110, 0, false);
                    }
                } else {
                    if let Some(v) = &item.label_light {
                        stop_prop(v, "Opacity");
                        let _ = v.SetOpacity(light_to);
                    }
                    if let Some(v) = &item.label_dark {
                        stop_prop(v, "Opacity");
                        let _ = v.SetOpacity(dark_to);
                    }
                }
                item.label_mode = mode;
            }
            if item.tab == Tab::Notif {
                let show_dot = unread > 0 && cur != Tab::Notif && self.dragging != Some(Tab::Notif);
                if show_dot != item.dot_shown {
                    if let Some(dvis) = &item.unread_dot {
                        let to = if show_dot { 1.0 } else { 0.0 };
                        if animate {
                            key_scalar(&self.comp, dvis, "Opacity", None, to, 120, 0, false);
                        } else {
                            stop_prop(dvis, "Opacity");
                            let _ = dvis.SetOpacity(to);
                        }
                    }
                    item.dot_shown = show_dot;
                }
            }
        }
    }

    pub fn sync(
        &mut self,
        p: &mut Painter,
        cur: Tab,
        order: &[Tab; 5],
        unread: usize,
        battery: Option<(u8, bool)>,
        animate: bool,
    ) {
        let mut sx = self.track_x + self.pad;
        for &t in order {
            let ti = tab_idx(t);
            let tw = self.items[ti].w;
            if self.dragging != Some(t) && (self.items[ti].slot_x - sx).abs() > 0.25 {
                if animate {
                    if let Ok(o) = self.items[ti].outer.cast::<CompositionObject>() {
                        spring(
                            &self.comp,
                            &o,
                            "Offset.X",
                            sx,
                            n_motion::PILL_RATIO,
                            n_motion::PILL_PERIOD_MS,
                        );
                    }
                } else {
                    stop_prop(&self.items[ti].outer, "Offset.X");
                    let _ = self.items[ti].outer.SetOffset(Vector3 {
                        X: sx,
                        Y: 0.0,
                        Z: 0.0,
                    });
                }
            }
            self.items[ti].slot_x = sx;
            sx += tw;
        }

        let cur_idx = tab_idx(cur);
        let cur_x = self.items[cur_idx].slot_x;
        let cur_w = self.items[cur_idx].w;
        if self.dragging == Some(cur) {
            if self.pill_visible {
                if animate {
                    key_scalar(
                        &self.comp,
                        &self.active_pill,
                        "Opacity",
                        None,
                        0.0,
                        100,
                        0,
                        false,
                    );
                } else {
                    stop_prop(&self.active_pill, "Opacity");
                    let _ = self.active_pill.SetOpacity(0.0);
                }
                self.pill_visible = false;
            }
        } else {
            if !self.pill_visible {
                if animate {
                    key_scalar(
                        &self.comp,
                        &self.active_pill,
                        "Opacity",
                        None,
                        1.0,
                        120,
                        0,
                        false,
                    );
                } else {
                    stop_prop(&self.active_pill, "Opacity");
                    let _ = self.active_pill.SetOpacity(1.0);
                }
                self.pill_visible = true;
            }
            if (self.pill_x - cur_x).abs() > 0.25 || (self.pill_w - cur_w).abs() > 0.25 {
                if animate {
                    spring_val(
                        &self.comp,
                        &self.active_pill,
                        "Offset.X",
                        cur_x,
                        n_motion::PILL_RATIO,
                        n_motion::PILL_PERIOD_MS,
                    );
                    spring_val(
                        &self.comp,
                        &self.active_pill,
                        "Size.X",
                        cur_w,
                        n_motion::PILL_RATIO,
                        n_motion::PILL_PERIOD_MS,
                    );
                    spring_val(
                        &self.comp,
                        &self.active_pill_geo,
                        "Size.X",
                        cur_w,
                        n_motion::PILL_RATIO,
                        n_motion::PILL_PERIOD_MS,
                    );
                } else {
                    stop_prop(&self.active_pill, "Offset.X");
                    stop_prop(&self.active_pill, "Size.X");
                    stop_prop(&self.active_pill_geo, "Size.X");
                    let _ = self.active_pill.SetOffset(Vector3 {
                        X: cur_x,
                        Y: self.pill_y,
                        Z: 0.0,
                    });
                    let _ = self.active_pill.SetSize(Vector2 {
                        X: cur_w,
                        Y: self.pill_h,
                    });
                    let _ = self.active_pill_geo.SetSize(Vector2 {
                        X: cur_w,
                        Y: self.pill_h,
                    });
                }
                self.pill_x = cur_x;
                self.pill_w = cur_w;
            }
        }

        self.apply_tab_labels(cur, unread, animate);
        if battery != self.last_battery {
            self.paint_battery(p, battery);
        }
    }

    pub fn begin_hold(&mut self, tab: Tab, hold_ms: u32, animate: bool) {
        self.cancel_hold(animate);
        self.holding = Some(tab);
        if !animate {
            return;
        }
        let item = &self.items[tab_idx(tab)];
        let center = Vector3 {
            X: item.w / 2.0,
            Y: self.cy,
            Z: 0.0,
        };
        let _ = motion::spring_scale(&self.comp, &item.outer, center, 0.96, 0.9, 100);
        let delay = 120u32;
        let fill_ms = hold_ms.saturating_sub(delay).max(160);
        key_scalar(
            &self.comp,
            &item.hold_fill,
            "Opacity",
            Some(0.0),
            1.0,
            100,
            delay,
            false,
        );
        key_scalar(
            &self.comp,
            &item.hold_fill,
            "Scale.X",
            Some(0.0),
            1.0,
            fill_ms,
            delay,
            true,
        );
    }

    pub fn cancel_hold(&mut self, animate: bool) {
        let Some(tab) = self.holding.take() else {
            return;
        };
        let item = &self.items[tab_idx(tab)];
        stop_prop(&item.hold_fill, "Scale.X");
        stop_prop(&item.hold_fill, "Opacity");
        if animate {
            key_scalar(
                &self.comp,
                &item.hold_fill,
                "Opacity",
                None,
                0.0,
                90,
                0,
                false,
            );
            if self.dragging != Some(tab) {
                let center = Vector3 {
                    X: item.w / 2.0,
                    Y: self.cy,
                    Z: 0.0,
                };
                let _ = motion::spring_scale(&self.comp, &item.outer, center, 1.0, 0.85, 110);
            }
        } else {
            let _ = item.hold_fill.SetOpacity(0.0);
            let _ = item.hold_fill.SetScale(Vector3 {
                X: 0.0,
                Y: 1.0,
                Z: 1.0,
            });
            if self.dragging != Some(tab) {
                stop_prop(&item.outer, "Scale.X");
                stop_prop(&item.outer, "Scale.Y");
                let _ = item.outer.SetScale(Vector3 {
                    X: 1.0,
                    Y: 1.0,
                    Z: 1.0,
                });
            }
        }
    }

    pub fn begin_drag(&mut self, tab: Tab, cur: Tab, unread: usize, animate: bool) -> (f32, f32) {
        self.cancel_hold(animate);
        self.dragging = Some(tab);
        let ti = tab_idx(tab);
        let (slot_x, tw) = (self.items[ti].slot_x, self.items[ti].w);

        if let (Ok(kids), Ok(vis)) = (
            self.tabs_layer.Children(),
            self.items[ti].outer.cast::<Visual>(),
        ) {
            let _ = kids.Remove(&vis);
            let _ = kids.InsertAtTop(&self.items[ti].outer);
        }

        if animate {
            let center = Vector3 {
                X: tw / 2.0,
                Y: self.cy,
                Z: 0.0,
            };
            let _ =
                motion::spring_scale(&self.comp, &self.items[ti].outer, center, 1.07, 0.78, 130);
            key_scalar(
                &self.comp,
                &self.items[ti].drag_pill,
                "Opacity",
                None,
                1.0,
                110,
                0,
                false,
            );
            key_scalar(
                &self.comp,
                &self.drag_frame,
                "Opacity",
                None,
                1.0,
                130,
                0,
                false,
            );
            if tab == cur {
                key_scalar(
                    &self.comp,
                    &self.active_pill,
                    "Opacity",
                    None,
                    0.0,
                    100,
                    0,
                    false,
                );
                self.pill_visible = false;
            }
        } else {
            let _ = self.items[ti].outer.SetScale(Vector3 {
                X: 1.07,
                Y: 1.07,
                Z: 1.0,
            });
            let _ = self.items[ti].drag_pill.SetOpacity(1.0);
            let _ = self.drag_frame.SetOpacity(1.0);
            if tab == cur {
                let _ = self.active_pill.SetOpacity(0.0);
                self.pill_visible = false;
            }
        }

        self.apply_tab_labels(cur, unread, animate);
        (slot_x, tw)
    }

    pub fn move_drag(&mut self, tab: Tab, raw_x: f32) -> (f32, f32) {
        let ti = tab_idx(tab);
        let tw = self.items[ti].w;
        let min_x = self.track_x + self.pad;
        let max_x = self.track_x + self.track_w - self.pad - tw;
        let clamped = raw_x.clamp(min_x, max_x.max(min_x));
        stop_prop(&self.items[ti].outer, "Offset.X");
        let _ = self.items[ti].outer.SetOffset(Vector3 {
            X: clamped,
            Y: 0.0,
            Z: 0.0,
        });
        (clamped, clamped + tw / 2.0)
    }

    pub fn end_drag(
        &mut self,
        p: &mut Painter,
        cur: Tab,
        order: &[Tab; 5],
        unread: usize,
        battery: Option<(u8, bool)>,
        drop_x: f32,
        animate: bool,
    ) {
        let Some(tab) = self.dragging.take() else {
            return;
        };
        let ti = tab_idx(tab);
        let tw = self.items[ti].w;

        let mut sx = self.track_x + self.pad;
        let mut final_slot_x = sx;
        for &t in order {
            let idx = tab_idx(t);
            self.items[idx].slot_x = sx;
            if t == tab {
                final_slot_x = sx;
            }
            sx += self.items[idx].w;
        }

        stop_prop(&self.items[ti].outer, "Offset.X");
        stop_prop(&self.items[ti].outer, "Scale.X");
        stop_prop(&self.items[ti].outer, "Scale.Y");
        if animate {
            let _ = self.items[ti].outer.SetOffset(Vector3 {
                X: drop_x,
                Y: 0.0,
                Z: 0.0,
            });
            spring_val(
                &self.comp,
                &self.items[ti].outer,
                "Offset.X",
                final_slot_x,
                n_motion::DRAG_SETTLE_RATIO,
                n_motion::DRAG_SETTLE_PERIOD_MS,
            );
            let center = Vector3 {
                X: tw / 2.0,
                Y: self.cy,
                Z: 0.0,
            };
            let _ = motion::spring_scale(
                &self.comp,
                &self.items[ti].outer,
                center,
                1.0,
                n_motion::DRAG_SETTLE_RATIO,
                n_motion::DRAG_SETTLE_PERIOD_MS,
            );
            key_scalar(
                &self.comp,
                &self.items[ti].drag_pill,
                "Opacity",
                None,
                0.0,
                140,
                0,
                false,
            );
            key_scalar(
                &self.comp,
                &self.drag_frame,
                "Opacity",
                None,
                0.0,
                140,
                0,
                false,
            );
        } else {
            let _ = self.items[ti].outer.SetOffset(Vector3 {
                X: final_slot_x,
                Y: 0.0,
                Z: 0.0,
            });
            let _ = self.items[ti].outer.SetScale(Vector3 {
                X: 1.0,
                Y: 1.0,
                Z: 1.0,
            });
            let _ = self.items[ti].drag_pill.SetOpacity(0.0);
            let _ = self.drag_frame.SetOpacity(0.0);
        }

        if tab == cur {
            stop_prop(&self.active_pill, "Offset.X");
            stop_prop(&self.active_pill, "Size.X");
            stop_prop(&self.active_pill_geo, "Size.X");
            stop_prop(&self.active_pill, "Opacity");
            let _ = self.active_pill.SetSize(Vector2 {
                X: tw,
                Y: self.pill_h,
            });
            let _ = self.active_pill_geo.SetSize(Vector2 {
                X: tw,
                Y: self.pill_h,
            });
            if animate {
                let _ = self.active_pill.SetOffset(Vector3 {
                    X: drop_x,
                    Y: self.pill_y,
                    Z: 0.0,
                });
                spring_val(
                    &self.comp,
                    &self.active_pill,
                    "Offset.X",
                    final_slot_x,
                    n_motion::DRAG_SETTLE_RATIO,
                    n_motion::DRAG_SETTLE_PERIOD_MS,
                );
                key_scalar(
                    &self.comp,
                    &self.active_pill,
                    "Opacity",
                    None,
                    1.0,
                    140,
                    0,
                    false,
                );
            } else {
                let _ = self.active_pill.SetOffset(Vector3 {
                    X: final_slot_x,
                    Y: self.pill_y,
                    Z: 0.0,
                });
                let _ = self.active_pill.SetOpacity(1.0);
            }
            self.pill_x = final_slot_x;
            self.pill_w = tw;
            self.pill_visible = true;
        }

        self.sync(p, cur, order, unread, battery, animate);
    }

    pub fn slot_centers(&self, order: &[Tab; 5]) -> [f32; 5] {
        let mut sx = self.track_x + self.pad;
        let mut centers = [0.0f32; 5];
        for (i, &t) in order.iter().enumerate() {
            let w = self.items[tab_idx(t)].w;
            centers[i] = sx + w / 2.0;
            sx += w;
        }
        centers
    }

    pub fn push_regions(&self, order: &[Tab; 5], regions: &mut Vec<Region>) {
        let mut sx = self.track_x + self.pad;
        let ry = self.cy - self.bh / 2.0 - self.pad;
        let rh = self.bh + 2.0 * self.pad;
        for &t in order {
            let item = &self.items[tab_idx(t)];
            regions.push(Region {
                x: sx,
                y: ry,
                w: item.w,
                h: rh,
                action: Action::Tab(t),
                vis: Some(item.hover.clone()),
                center: Some((item.w / 2.0, self.cy)),
            });
            sx += item.w;
        }
        let (gx, gy, gw, gh) = self.gear_rect;
        regions.push(Region {
            x: gx,
            y: gy,
            w: gw,
            h: gh,
            action: Action::Settings,
            vis: Some(self.gear_vis.clone()),
            center: None,
        });
    }
}
