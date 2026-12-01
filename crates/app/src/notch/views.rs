use super::draw::{white, Anchor, Painter, WHITE};
use crate::prefs::tr;
use azr_core::island::timer::{format_mmss, Phase, Timer};
use azr_core::notch::glance::Item;
use azr_core::notch::state::{Activity, Look, Tab, View};
use azr_core::symbols::Sym;
use windows::UI::Color;
use windows::UI::Composition::{CompositionDrawingSurface, ContainerVisual, SpriteVisual};
use windows_numerics::Vector3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditTarget {
    TodoInput,
    Note,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    PlayPause,
    Next,
    Prev,
    Seek(f32, f32),
    Tab(Tab),
    ShelfItem(usize),
    ShelfClear,
    Zone(usize),
    Settings,
    TimerToggle,
    TimerReset,
    TimerPlus,
    TimerMinus,
    CalDay(i32),
    SendDone,
    TodoInput,
    TodoToggle(usize),
    TodoDelete(usize),
    TodoClearDone,
    NoteFocus,
    NoteClear,
    NotifDismiss(usize),
    NotifDismissTop,
    NotifClear,
}

pub const VISIBLE_TODOS: usize = 3;
pub const VISIBLE_NOTE_LINES: usize = 6;
pub const VISIBLE_NOTIFS: usize = 2;
pub const NOTE_TEXT_MAX_W_DP: f32 = 206.0;

pub fn tasks_split_x(x0: f32, dpi: f32) -> f32 {
    x0 + (14.0 + 314.0 + 5.0) * dpi
}

pub struct Region {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub action: Action,
    pub vis: Option<ContainerVisual>,
    pub center: Option<(f32, f32)>,
}

fn kids(c: &ContainerVisual) -> i32 {
    c.Children().and_then(|k| k.Count()).unwrap_or(0)
}

fn group_since(c: &ContainerVisual, n0: i32) -> Option<ContainerVisual> {
    let col = c.Children().ok()?;
    let mut all = Vec::new();
    let it = col.First().ok()?;
    while it.HasCurrent().unwrap_or(false) {
        all.push(it.Current().ok()?);
        let _ = it.MoveNext();
    }
    let added = all.get(n0.max(0) as usize..)?;
    if added.is_empty() {
        return None;
    }
    let g = c.Compositor().ok()?.CreateContainerVisual().ok()?;
    let gk = g.Children().ok()?;
    for v in added {
        col.Remove(v).ok()?;
        gk.InsertAtTop(v).ok()?;
    }
    col.InsertAtTop(&g).ok()?;
    Some(g)
}

impl Region {
    pub fn hit(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    pub fn center_pt(&self) -> Vector3 {
        let (cx, cy) = self
            .center
            .unwrap_or((self.x + self.w / 2.0, self.y + self.h / 2.0));
        Vector3 {
            X: cx,
            Y: cy,
            Z: 0.0,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Frame {
    pub x0: f32,
    pub w: f32,
    pub h: f32,
}

pub struct Data<'a> {
    pub battery: Option<(u8, bool)>,
    pub timer: &'a Timer,
    pub now_ms: i64,
    pub glance: Option<(Item, String)>,
    pub media: Option<MediaView<'a>>,
    pub lyrics: LyricsView<'a>,
    pub shelf: Vec<(&'a str, Option<&'a CompositionDrawingSurface>)>,
    pub drop_zone: Option<usize>,
    pub drop_count: usize,
    pub privacy: (bool, bool),
    pub download: Option<DownloadView<'a>>,
    pub cal: CalView<'a>,
    pub send: Option<SendView<'a>>,
    pub send_zone: bool,
    pub tasks: TasksView<'a>,
    pub notifs: NotifView<'a>,
}

pub struct NotifItemView<'a> {
    pub notif: &'a azr_core::notch::notif::Notif,
    pub icon: Option<&'a CompositionDrawingSurface>,
}

pub struct NotifView<'a> {
    pub items: Vec<NotifItemView<'a>>,
    pub unread: usize,
    pub scroll: usize,
}

pub struct TasksView<'a> {
    pub todos: &'a [azr_core::notch::notes::Todo],
    pub draft: &'a str,
    pub note: &'a str,
    pub editing: Option<EditTarget>,
    pub todo_scroll: usize,
    pub note_scroll: usize,
}

pub struct SendView<'a> {
    pub qr: Option<&'a CompositionDrawingSurface>,
    pub qr_px: f32,
    pub title: String,
    pub status: String,
    pub frac: f32,
    pub done: bool,
    pub error: bool,
}

pub type Date = (i32, u32, u32);

pub struct CalView<'a> {
    pub today: Date,
    pub sel: Date,
    pub events: Events<'a>,
}

pub enum Events<'a> {
    Loading,
    Unavailable,
    List(&'a [azr_platform::agenda::Event]),
}

pub struct DownloadView<'a> {
    pub icon: Option<&'a CompositionDrawingSurface>,
    pub label: String,
    pub frac: Option<f32>,
    pub done: bool,
    pub up: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LyrState {
    Idle,
    Loading,
    Ready,
    Missing,
}

pub struct LyricsView<'a> {
    pub lines: Option<&'a azr_core::notch::lyrics::Lyrics>,
    pub state: LyrState,
    pub pos_ms: i64,
    pub lrclib: bool,
}

pub struct MediaView<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub playing: bool,
    pub pos_ms: i64,
    pub dur_ms: i64,
    pub can_seek: bool,
    pub art: Option<&'a CompositionDrawingSurface>,
    pub tint: Option<[u8; 3]>,
    pub drag: Option<f32>,
}

#[derive(Default)]
pub struct Live {
    pub bars: Vec<SpriteVisual>,
    pub timeline: Option<Timeline>,
    pub lyric: Option<SpriteVisual>,
    pub lyric_scroll: Option<windows::UI::Composition::ContainerVisual>,
    pub lyric_shift: f32,
    pub todo_scroll: Option<ContainerVisual>,
    pub todo_stride: f32,
    pub todo_thumb: Option<SpriteVisual>,
    pub todo_thumb_y: Option<f32>,
    pub todo_checks: Vec<(usize, ContainerVisual, f32, f32)>,
    pub note_scroll: Option<ContainerVisual>,
    pub note_stride: f32,
    pub note_thumb: Option<SpriteVisual>,
    pub note_thumb_y: Option<f32>,
    pub notif_scroll: Option<ContainerVisual>,
    pub notif_stride: f32,
    pub notif_thumb: Option<SpriteVisual>,
    pub notif_thumb_y: Option<f32>,
}

const ORANGE: [u8; 3] = [255, 159, 10];
const GREEN: [u8; 3] = [48, 209, 88];

fn card(p: &Painter, c: &ContainerVisual, x: f32, y: f32, w: f32, h: f32) {
    p.rect(c, x, y, w, h, p.px(18.0), white(18));
}

pub fn draw(
    p: &mut Painter,
    c: &ContainerVisual,
    look: Look,
    f: Frame,
    d: &Data,
    regions: &mut Vec<Region>,
    live: &mut Live,
) {
    match look.view {
        View::Rest => {}
        View::Compact(Activity::Timer) | View::Compact(Activity::TimerEnding) => {
            let urgent = look.view == View::Compact(Activity::TimerEnding);
            compact_timer(p, c, f, d, urgent)
        }
        View::Compact(Activity::Charging) => compact_charging(p, c, f, d),
        View::Compact(Activity::Glance) => compact_glance(p, c, f, d),
        View::Compact(Activity::Music) => compact_music(p, c, f, d, live, f.h),
        View::Compact(Activity::Lyrics) => compact_lyrics(p, c, f, d, live),
        View::Compact(Activity::Shelf) => compact_shelf(p, c, f, d),
        View::Compact(Activity::Download) => compact_download(p, c, f, d),
        View::Compact(Activity::Notif) => compact_notif(p, c, f, d, regions),
        View::Compact(Activity::Player) => compact_player(p, c, f, d, regions, live),
        View::Open(tab) => match tab {
            Tab::Play => play(p, c, f, d, regions, live),
            Tab::Shelf if d.send.is_some() => send_card(p, c, f, d, regions),
            Tab::Shelf if d.shelf.is_empty() => shelf_empty(p, c, f),
            Tab::Shelf => shelf_tab(p, c, f, d, regions),
            Tab::Timer => timer(p, c, f, d, regions),
            Tab::Tasks => tasks(p, c, f, d, regions, live),
            Tab::Notif => notif_tab(p, c, f, d, regions, live),
        },
        View::Drop => drop_zones(p, c, f, d, regions),
    }
    if matches!(look.view, View::Rest | View::Compact(_)) {
        privacy_dots(p, c, f, d.privacy);
    }
}

fn privacy_dots(p: &mut Painter, c: &ContainerVisual, f: Frame, (mic, cam): (bool, bool)) {
    let (r, cy) = (p.px(3.0), f.h / 2.0);
    let mut x = f.x0 + f.w - p.px(7.0);
    for (on, rgb) in [(mic, ORANGE), (cam, GREEN)] {
        if on {
            p.rect(
                c,
                x - r,
                cy - r,
                2.0 * r,
                2.0 * r,
                r,
                Color {
                    A: 255,
                    R: rgb[0],
                    G: rgb[1],
                    B: rgb[2],
                },
            );
            x -= p.px(9.0);
        }
    }
}

pub(super) fn count_text(n: usize) -> String {
    if crate::prefs::get().lang == azr_core::i18n::Lang::En {
        format!("{n} {}", if n == 1 { "file" } else { "files" })
    } else {
        format!("{n} tệp")
    }
}

fn compact_shelf(p: &mut Painter, c: &ContainerVisual, f: Frame, d: &Data) {
    let cy = f.h / 2.0;
    p.sym(c, Sym::Tray, f.x0 + p.px(22.0), cy, 15.0, WHITE, 0.9);
    let th = p.px(12.5) * 1.3;
    p.text(
        c,
        &count_text(d.shelf.len()),
        f.x0 + f.w - p.px(16.0),
        cy - th / 2.0,
        12.5,
        600,
        WHITE,
        0.95,
        Anchor::Right,
        f.w / 2.0,
    );
}

fn drop_zones(p: &mut Painter, c: &ContainerVisual, f: Frame, d: &Data, regions: &mut Vec<Region>) {
    let (pad, gap) = (p.px(14.0), p.px(10.0));
    let all = [
        (0usize, Sym::Tray, "Keep on Shelf"),
        (1, Sym::ArrowUp, "Send"),
        (2, Sym::Folder, "Copy to\u{2026}"),
        (3, Sym::Grid, "Open with\u{2026}"),
    ];
    let zones: Vec<_> = all
        .into_iter()
        .filter(|z| z.0 != 1 || d.send_zone)
        .collect();
    let n = zones.len() as f32;
    let zw = (f.w - 2.0 * pad - (n - 1.0) * gap) / n;
    let (top, zh) = (pad, f.h - 2.0 * pad);
    let accent = crate::prefs::accent();
    for (k, (i, s, label)) in zones.iter().enumerate() {
        let i = *i;
        let x = f.x0 + pad + k as f32 * (zw + gap);
        let on = d.drop_zone == Some(i);
        let fill = if on {
            Color {
                A: 230,
                R: accent[0],
                G: accent[1],
                B: accent[2],
            }
        } else {
            white(22)
        };
        p.rect(c, x, top, zw, zh, p.px(18.0), fill);
        p.sym(
            c,
            *s,
            x + zw / 2.0,
            top + zh / 2.0 - p.px(12.0),
            22.0,
            WHITE,
            if on { 1.0 } else { 0.85 },
        );
        let th = p.px(12.5) * 1.3;
        p.text(
            c,
            tr(label),
            x + zw / 2.0,
            top + zh / 2.0 + p.px(10.0) - th / 2.0 + p.px(6.0),
            12.5,
            600,
            WHITE,
            if on { 1.0 } else { 0.85 },
            Anchor::Center,
            zw - p.px(12.0),
        );
        regions.push(Region {
            x,
            y: top,
            w: zw,
            h: zh,
            action: Action::Zone(i),
            vis: None,
            center: None,
        });
    }
    if d.drop_count > 0 {
        let th = p.px(10.5) * 1.3;
        p.text(
            c,
            &count_text(d.drop_count),
            f.x0 + f.w / 2.0,
            f.h - pad / 2.0 - th / 2.0 - p.px(1.0),
            10.5,
            500,
            WHITE,
            0.55,
            Anchor::Center,
            f.w,
        );
    }
}

fn send_card(p: &mut Painter, c: &ContainerVisual, f: Frame, d: &Data, regions: &mut Vec<Region>) {
    let Some(sv) = &d.send else { return };
    let pad = p.px(14.0);
    let (top, h) = (p.px(48.0), f.h - p.px(48.0) - pad);
    let (x0, w) = (f.x0 + pad, f.w - 2.0 * pad);
    card(p, c, x0, top, w, h);
    let s = h - p.px(16.0);
    let (qx, qy) = (x0 + p.px(8.0), top + p.px(8.0));
    if sv.error {
        p.rect(c, qx, qy, s, s, p.px(14.0), white(20));
        p.sym(c, Sym::Wifi, qx + s / 2.0, qy + s / 2.0, 30.0, WHITE, 0.45);
    } else {
        p.rect(
            c,
            qx,
            qy,
            s,
            s,
            p.px(14.0),
            Color {
                A: 255,
                R: 255,
                G: 255,
                B: 255,
            },
        );
        if let Some(q) = sv.qr {
            let inset = ((s - sv.qr_px) / 2.0).round();
            p.place(c, q, qx + inset, qy + inset, sv.qr_px, sv.qr_px, 1.0);
        }
    }
    let tx = qx + s + p.px(18.0);
    let tw = x0 + w - p.px(16.0) - tx;
    let accent = crate::prefs::accent();
    if sv.error {
        p.text(
            c,
            tr("Not connected to a local network"),
            tx,
            top + p.px(16.0),
            14.0,
            700,
            WHITE,
            1.0,
            Anchor::Left,
            tw,
        );
        p.text(
            c,
            tr("Connect this laptop to the same Wi-Fi as the phone."),
            tx,
            top + p.px(40.0),
            12.0,
            500,
            WHITE,
            0.6,
            Anchor::Left,
            tw,
        );
    } else {
        p.text(
            c,
            &p.fit(&sv.title, 14.0, 700, tw),
            tx,
            top + p.px(12.0),
            14.0,
            700,
            WHITE,
            1.0,
            Anchor::Left,
            tw + p.px(4.0),
        );
        p.text(
            c,
            &p.fit(
                tr("Scan the QR with your phone camera (same Wi-Fi)"),
                11.5,
                500,
                tw,
            ),
            tx,
            top + p.px(33.0),
            11.5,
            500,
            WHITE,
            0.6,
            Anchor::Left,
            tw + p.px(4.0),
        );
        let green = Color {
            A: 255,
            R: GREEN[0],
            G: GREEN[1],
            B: GREEN[2],
        };
        p.text(
            c,
            &sv.status,
            tx,
            top + p.px(55.0),
            12.0,
            600,
            if sv.done { GREEN } else { WHITE },
            0.95,
            Anchor::Left,
            tw,
        );
        let (by, bh) = (top + p.px(76.0), p.px(4.0));
        let bar = tw - p.measure(tr("Done"), 12.0, 600) - p.px(28.0 + 16.0);
        p.rect(c, tx, by, bar, bh, bh / 2.0, white(30));
        if sv.frac > 0.0 {
            p.rect(
                c,
                tx,
                by,
                (bar * sv.frac.clamp(0.0, 1.0)).max(bh),
                bh,
                bh / 2.0,
                green,
            );
        }
        p.text(
            c,
            tr("Allow Azr in Windows Firewall if asked."),
            tx,
            top + h - p.px(22.0),
            10.0,
            500,
            WHITE,
            0.4,
            Anchor::Left,
            tw - p.px(100.0),
        );
    }
    let label = tr("Done");
    let (bw, bh) = (p.measure(label, 12.0, 600) + p.px(28.0), p.px(28.0));
    let (bx, by) = (x0 + w - p.px(14.0) - bw, top + h - p.px(12.0) - bh);
    p.rect(
        c,
        bx,
        by,
        bw,
        bh,
        bh / 2.0,
        Color {
            A: 255,
            R: accent[0],
            G: accent[1],
            B: accent[2],
        },
    );
    let th = p.px(12.0) * 1.3;
    p.text(
        c,
        label,
        bx + bw / 2.0,
        by + bh / 2.0 - th / 2.0,
        12.0,
        600,
        WHITE,
        1.0,
        Anchor::Center,
        bw,
    );
    regions.push(Region {
        x: bx,
        y: by,
        w: bw,
        h: bh,
        action: Action::SendDone,
        vis: None,
        center: None,
    });
}

fn shelf_tab(p: &mut Painter, c: &ContainerVisual, f: Frame, d: &Data, regions: &mut Vec<Region>) {
    let pad = p.px(14.0);
    let (top, h) = (p.px(48.0), f.h - p.px(48.0) - pad);
    let (x0, w) = (f.x0 + pad, f.w - 2.0 * pad);
    card(p, c, x0, top, w, h);
    p.text(
        c,
        &count_text(d.shelf.len()),
        x0 + p.px(14.0),
        top + p.px(9.0),
        11.5,
        600,
        WHITE,
        0.5,
        Anchor::Left,
        w / 2.0,
    );
    let clear = tr("Clear");
    let cw = p.measure(clear, 11.5, 600) + p.px(4.0);
    let accent = crate::prefs::accent();
    p.text(
        c,
        clear,
        x0 + w - p.px(14.0),
        top + p.px(9.0),
        11.5,
        600,
        accent,
        0.95,
        Anchor::Right,
        cw + 4.0,
    );
    regions.push(Region {
        x: x0 + w - p.px(14.0) - cw - p.px(6.0),
        y: top + p.px(2.0),
        w: cw + p.px(12.0),
        h: p.px(24.0),
        action: Action::ShelfClear,
        vis: None,
        center: None,
    });
    let (tw, th, gap) = (p.px(96.0), p.px(78.0), p.px(8.0));
    let ty = top + p.px(28.0);
    let max = ((w - p.px(20.0) + gap) / (tw + gap)).floor().max(1.0) as usize;
    let extra = d.shelf.len().saturating_sub(max);
    for (i, (name, icon)) in d.shelf.iter().take(max).enumerate() {
        let x = x0 + p.px(10.0) + i as f32 * (tw + gap);
        if extra > 0 && i == max - 1 {
            p.rect(c, x, ty, tw, th, p.px(14.0), white(14));
            let t = p.px(13.0) * 1.3;
            p.text(
                c,
                &format!("+{}", extra + 1),
                x + tw / 2.0,
                ty + th / 2.0 - t / 2.0,
                13.0,
                600,
                WHITE,
                0.7,
                Anchor::Center,
                tw,
            );
            break;
        }
        let n0 = kids(c);
        let isz = p.px(40.0);
        match icon {
            Some(s) => {
                p.image(
                    c,
                    s,
                    x + (tw - isz) / 2.0,
                    ty + p.px(6.0),
                    isz,
                    isz,
                    p.px(6.0),
                );
            }
            None => p.sym(
                c,
                Sym::Folder,
                x + tw / 2.0,
                ty + p.px(26.0),
                26.0,
                WHITE,
                0.7,
            ),
        }
        let shown = p.fit(name, 11.0, 500, tw - p.px(8.0));
        p.text(
            c,
            &shown,
            x + tw / 2.0,
            ty + p.px(52.0),
            11.0,
            500,
            WHITE,
            0.9,
            Anchor::Center,
            tw - p.px(6.0),
        );
        regions.push(Region {
            x,
            y: ty,
            w: tw,
            h: th,
            action: Action::ShelfItem(i),
            vis: group_since(c, n0),
            center: None,
        });
    }
}

fn compact_timer(p: &mut Painter, c: &ContainerVisual, f: Frame, d: &Data, urgent: bool) {
    let cy = f.h / 2.0;
    let rgb = if urgent { ORANGE } else { WHITE };
    p.sym(c, Sym::Stopwatch, f.x0 + p.px(20.0), cy, 15.0, rgb, 0.95);
    let t = format_mmss(d.timer.remaining_secs(d.now_ms));
    let th = p.px(13.0) * 1.3;
    p.text(
        c,
        &t,
        f.x0 + f.w - p.px(16.0),
        cy - th / 2.0,
        13.0,
        600,
        rgb,
        1.0,
        Anchor::Right,
        f.w,
    );
}

fn accent_or(t: Option<[u8; 3]>) -> [u8; 3] {
    t.unwrap_or_else(crate::prefs::accent)
}

fn current_line(d: &Data) -> String {
    match d.lyrics.lines {
        Some(l) => l.current(d.lyrics.pos_ms).unwrap_or("\u{266A}").to_string(),
        None => String::new(),
    }
}

fn compact_lyrics(p: &mut Painter, c: &ContainerVisual, f: Frame, d: &Data, live: &mut Live) {
    compact_music(p, c, f, d, live, f.h);
    let left = f.x0 + p.px(12.0 + 20.0 + 10.0);
    let right = f.x0 + f.w - p.px(14.0 + 27.0 + 10.0);
    let max = (right - left).max(p.px(20.0));
    let line = current_line(d);
    let shown = p.fit(&line, 13.0, 600, max);
    let th = p.px(13.0) * 1.3;
    let (_, v) = p.text_v(
        c,
        &shown,
        (left + right) / 2.0,
        f.h / 2.0 - th / 2.0,
        13.0,
        600,
        WHITE,
        1.0,
        Anchor::Center,
        max + p.px(2.0),
    );
    live.lyric = v;
}

fn compact_player(
    p: &mut Painter,
    c: &ContainerVisual,
    f: Frame,
    d: &Data,
    regions: &mut Vec<Region>,
    live: &mut Live,
) {
    let Some(m) = &d.media else { return };
    let a = p.px(52.0);
    let (ax, ay) = (f.x0 + p.px(22.0), p.px(10.0));
    match m.art {
        Some(s) => {
            p.image(c, s, ax, ay, a, a, p.px(12.0));
        }
        None => {
            p.rect(c, ax, ay, a, a, p.px(12.0), white(36));
            p.sym(c, Sym::Note, ax + a / 2.0, ay + a / 2.0, 20.0, WHITE, 0.7);
        }
    }
    let (cx0, cy, step, hit) = (ax + a / 2.0, ay + a + p.px(17.0), p.px(24.0), p.px(24.0));
    let buttons = [
        (Action::Prev, Sym::Backward, 12.0),
        (
            Action::PlayPause,
            if m.playing { Sym::Pause } else { Sym::Play },
            14.0,
        ),
        (Action::Next, Sym::Forward, 12.0),
    ];
    for (i, (act, sym, size)) in buttons.into_iter().enumerate() {
        let cx = cx0 + (i as f32 - 1.0) * step;
        let n0 = kids(c);
        p.sym(c, sym, cx, cy, size, WHITE, 0.95);
        regions.push(Region {
            x: cx - hit / 2.0,
            y: cy - hit / 2.0,
            w: hit,
            h: hit,
            action: act,
            vis: group_since(c, n0),
            center: None,
        });
    }
    let lx = ax + a + p.px(28.0);
    let lw = f.x0 + f.w - p.px(22.0) - lx;
    let synced = d.lyrics.lines.is_some_and(|l| l.synced);
    if synced {
        lyrics_flow(
            p,
            c,
            lx,
            p.px(6.0),
            lw,
            f.h - p.px(12.0),
            d,
            live,
            Flow {
                size: 16.0,
                pad: 0.0,
                anchor: 0.36,
                card: false,
            },
        );
    } else {
        let th = p.px(16.0) * 1.3;
        let cy = f.h / 2.0;
        p.text(
            c,
            &p.fit(m.title, 16.0, 700, lw),
            lx,
            cy - th,
            16.0,
            700,
            WHITE,
            1.0,
            Anchor::Left,
            lw + p.px(4.0),
        );
        p.text(
            c,
            &p.fit(m.artist, 13.0, 500, lw),
            lx,
            cy + p.px(2.0),
            13.0,
            500,
            WHITE,
            0.6,
            Anchor::Left,
            lw + p.px(4.0),
        );
    }
}

fn compact_music(
    p: &mut Painter,
    c: &ContainerVisual,
    f: Frame,
    d: &Data,
    live: &mut Live,
    row_h: f32,
) {
    let Some(m) = &d.media else { return };
    let cy = row_h / 2.0;
    let a = p.px(20.0);
    match m.art {
        Some(s) => {
            p.image(c, s, f.x0 + p.px(12.0), cy - a / 2.0, a, a, p.px(6.0));
        }
        None => {
            p.rect(
                c,
                f.x0 + p.px(12.0),
                cy - a / 2.0,
                a,
                a,
                p.px(6.0),
                white(40),
            );
            p.sym(
                c,
                Sym::Note,
                f.x0 + p.px(12.0) + a / 2.0,
                cy,
                12.0,
                WHITE,
                0.8,
            );
        }
    }
    let rgb = accent_or(m.tint);
    let (bw, gap, bh) = (p.px(3.0), p.px(3.0), p.px(14.0));
    let right = f.x0 + f.w - p.px(14.0);
    let x0 = right - 5.0 * bw - 4.0 * gap;
    for i in 0..5 {
        if let Some(v) = p.rect(
            c,
            x0 + i as f32 * (bw + gap),
            cy - bh / 2.0,
            bw,
            bh,
            bw / 2.0,
            Color {
                A: 240,
                R: rgb[0],
                G: rgb[1],
                B: rgb[2],
            },
        ) {
            let _ = v.SetCenterPoint(Vector3 {
                X: bw / 2.0,
                Y: bh / 2.0,
                Z: 0.0,
            });
            let _ = v.SetScale(Vector3 {
                X: 1.0,
                Y: 0.3,
                Z: 1.0,
            });
            live.bars.push(v);
        }
    }
}

fn mmss(ms: i64) -> String {
    let s = (ms.max(0) + 500) / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

#[allow(clippy::too_many_arguments)]
pub struct Timeline {
    layer: ContainerVisual,
    sx: f32,
    sw: f32,
    sy: f32,
}

impl Timeline {
    pub fn update(&self, p: &mut Painter, pos_ms: i64, dur_ms: i64, drag: Option<f32>) {
        let c = &self.layer;
        if let Ok(children) = c.Children() {
            let _ = children.RemoveAll();
        }
        let (sx, sw, sy) = (self.sx, self.sw, self.sy);
        let th = p.px(5.0);
        let frac = drag
            .unwrap_or(if dur_ms > 0 {
                pos_ms as f32 / dur_ms as f32
            } else {
                0.0
            })
            .clamp(0.0, 1.0);
        p.rect(
            c,
            sx,
            sy - th / 2.0,
            (sw * frac).max(th),
            th,
            th / 2.0,
            white(236),
        );
        let kx = sx + sw * frac;
        if drag.is_some() {
            let (kw, kh) = (p.px(28.0), p.px(18.0));
            p.rect(
                c,
                kx - kw / 2.0,
                sy - kh / 2.0,
                kw,
                kh,
                kh / 2.0,
                white(125),
            );
            p.rect(
                c,
                kx - kw / 2.0 + p.px(1.5),
                sy - kh / 2.0 + p.px(1.5),
                kw - p.px(3.0),
                kh - p.px(3.0),
                (kh - p.px(3.0)) / 2.0,
                white(40),
            );
        } else {
            let (kw, kh) = (p.px(18.0), p.px(12.0));
            p.rect(
                c,
                kx - kw / 2.0,
                sy - kh / 2.0,
                kw,
                kh,
                kh / 2.0,
                white(250),
            );
        }
        let pos = if let Some(fr) = drag {
            (dur_ms as f32 * fr) as i64
        } else {
            pos_ms
        };
        let ty = sy + p.px(8.0);
        p.text(
            c,
            &mmss(pos),
            sx,
            ty,
            10.5,
            500,
            WHITE,
            0.55,
            Anchor::Left,
            sw / 2.0,
        );
        p.text(
            c,
            &format!("-{}", mmss(dur_ms - pos)),
            sx + sw,
            ty,
            10.5,
            500,
            WHITE,
            0.55,
            Anchor::Right,
            sw / 2.0,
        );
    }
}

fn music_card(
    p: &mut Painter,
    c: &ContainerVisual,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    m: &MediaView,
    regions: &mut Vec<Region>,
    live: &mut Live,
) {
    let tint = m.tint;
    let bg = match tint {
        Some(t) => Color {
            A: 48,
            R: t[0],
            G: t[1],
            B: t[2],
        },
        None => white(18),
    };
    p.rect(c, x, y, w, h, p.px(18.0), bg);
    let pad = p.px(14.0);
    let art = p.px(64.0);
    let (ax, ay) = (x + pad, y + pad);
    let glow = accent_or(tint);
    p.rect(
        c,
        ax - p.px(4.0),
        ay - p.px(2.0),
        art + p.px(8.0),
        art + p.px(8.0),
        p.px(18.0),
        Color {
            A: 60,
            R: glow[0],
            G: glow[1],
            B: glow[2],
        },
    );
    match m.art {
        Some(s) => {
            p.image(c, s, ax, ay, art, art, p.px(14.0));
        }
        None => {
            p.rect(c, ax, ay, art, art, p.px(14.0), white(40));
            p.sym(
                c,
                Sym::Note,
                ax + art / 2.0,
                ay + art / 2.0,
                24.0,
                WHITE,
                0.8,
            );
        }
    }
    let tx = ax + art + p.px(12.0);
    let tw = x + w - pad - tx;
    let title = p.fit(m.title, 13.5, 600, tw);
    p.text(
        c,
        &title,
        tx,
        ay + p.px(10.0),
        13.5,
        600,
        WHITE,
        1.0,
        Anchor::Left,
        tw + 2.0,
    );
    let artist = p.fit(m.artist, 12.0, 400, tw);
    p.text(
        c,
        &artist,
        tx,
        ay + p.px(30.0),
        12.0,
        400,
        WHITE,
        0.62,
        Anchor::Left,
        tw + 2.0,
    );

    let (sx, sw) = (x + pad, w - 2.0 * pad);
    let sy = ay + art + p.px(14.0);
    let th = p.px(5.0);
    p.rect(c, sx, sy - th / 2.0, sw, th, th / 2.0, white(52));
    if let Ok(layer) = p.comp.CreateContainerVisual() {
        if c.Children()
            .and_then(|children| children.InsertAtTop(&layer))
            .is_ok()
        {
            let timeline = Timeline { layer, sx, sw, sy };
            timeline.update(p, m.pos_ms, m.dur_ms, m.drag);
            live.timeline = Some(timeline);
        }
    }
    if m.can_seek && m.dur_ms > 0 {
        regions.push(Region {
            x: sx - p.px(6.0),
            y: sy - p.px(12.0),
            w: sw + p.px(12.0),
            h: p.px(24.0),
            action: Action::Seek(sx, sw),
            vis: None,
            center: None,
        });
    }
    let cy = y + h - p.px(20.0);
    let cx = x + w / 2.0;
    let gap = p.px(48.0);
    let items = [
        (Sym::Backward, cx - gap, 17.0, Action::Prev),
        (
            if m.playing { Sym::Pause } else { Sym::Play },
            cx,
            22.0,
            Action::PlayPause,
        ),
        (Sym::Forward, cx + gap, 17.0, Action::Next),
    ];
    for (s, bx, size, a) in items {
        let n0 = kids(c);
        p.sym(c, s, bx, cy, size, WHITE, 0.95);
        regions.push(Region {
            x: bx - p.px(20.0),
            y: cy - p.px(16.0),
            w: p.px(40.0),
            h: p.px(32.0),
            action: a,
            vis: group_since(c, n0),
            center: None,
        });
    }
}

fn compact_glance(p: &mut Painter, c: &ContainerVisual, f: Frame, d: &Data) {
    let Some((item, text)) = &d.glance else {
        return;
    };
    let cy = f.h / 2.0;
    let th = p.px(12.5) * 1.3;
    if *item == Item::Greeting {
        let max = f.w - p.px(32.0);
        let shown = p.fit(text, 12.5, 600, max);
        p.text(
            c,
            &shown,
            f.x0 + f.w / 2.0,
            cy - th / 2.0,
            12.5,
            600,
            WHITE,
            0.95,
            Anchor::Center,
            max + p.px(2.0),
        );
        return;
    }
    let left = f.x0 + p.px(14.0);
    let icon_w = match item {
        Item::Battery => {
            let (pct, ch) = d.battery.unwrap_or((0, false));
            p.battery(c, left, cy, pct, ch)
        }
        _ => {
            let sym = if *item == Item::Clock {
                Sym::Clock
            } else {
                Sym::Calendar
            };
            p.sym(c, sym, left + p.px(8.0), cy, 15.0, WHITE, 0.9);
            p.px(16.0)
        }
    };
    let right = f.x0 + f.w - p.px(16.0);
    let max = right - (left + icon_w + p.px(10.0));
    let shown = p.fit(text, 12.5, 600, max);
    p.text(
        c,
        &shown,
        right,
        cy - th / 2.0,
        12.5,
        600,
        WHITE,
        0.95,
        Anchor::Right,
        max + p.px(2.0),
    );
}

fn compact_download(p: &mut Painter, c: &ContainerVisual, f: Frame, d: &Data) {
    let Some(dl) = &d.download else { return };
    let cy = f.h / 2.0;
    let a = p.px(22.0);
    let ix = f.x0 + p.px(14.0);
    match dl.icon {
        Some(s) => {
            p.image(c, s, ix, cy - a / 2.0, a, a, p.px(6.0));
        }
        None => {
            p.rect(c, ix, cy - a / 2.0, a, a, a / 2.0, white(36));
            p.sym(
                c,
                if dl.up { Sym::ArrowUp } else { Sym::ArrowDown },
                ix + a / 2.0,
                cy,
                11.0,
                WHITE,
                0.9,
            );
        }
    }
    let (r, w) = (11.0, 2.6);
    let gx = f.x0 + f.w - p.px(16.0) - p.px(r + w / 2.0);
    let gy = p.px(15.0);
    p.arc(c, gx, gy, r, w, 0.0, 1.0, WHITE, 56);
    match (dl.frac, dl.done) {
        (_, true) => {
            p.arc(c, gx, gy, r, w, 0.0, 1.0, GREEN, 255);
        }
        (Some(fr), false) => {
            if fr > 0.002 {
                p.arc(c, gx, gy, r, w, 0.0, fr.clamp(0.0, 1.0), GREEN, 255);
            }
        }
        (None, false) => {
            if let Some((v, n)) = p.arc(c, gx, gy, r, w, 0.0, 0.24, GREEN, 255) {
                spin(p, &v, n, d.now_ms);
            }
        }
    }
    p.sym(
        c,
        if dl.done {
            Sym::Check
        } else if dl.up {
            Sym::ArrowUp
        } else {
            Sym::ArrowDown
        },
        gx,
        gy,
        12.0,
        WHITE,
        0.95,
    );
    let th = p.px(9.5) * 1.3;
    p.text(
        c,
        &dl.label,
        gx,
        f.h - p.px(2.0) - th,
        9.5,
        600,
        WHITE,
        0.95,
        Anchor::Center,
        p.px(40.0),
    );
}

fn spin(p: &Painter, v: &SpriteVisual, n: f32, now_ms: i64) {
    use windows::Foundation::TimeSpan;
    use windows::UI::Composition::{AnimationIterationBehavior, CompositionEasingFunction};
    use windows_core::{Interface, HSTRING};
    const PERIOD: i64 = 1100;
    let go = || -> windows_core::Result<()> {
        let phase = (now_ms.rem_euclid(PERIOD)) as f32 / PERIOD as f32 * 360.0;
        v.SetCenterPoint(Vector3 {
            X: n / 2.0,
            Y: n / 2.0,
            Z: 0.0,
        })?;
        let lin: CompositionEasingFunction = p.comp.CreateLinearEasingFunction()?.cast()?;
        let a = p.comp.CreateScalarKeyFrameAnimation()?;
        a.InsertKeyFrame(0.0, phase)?;
        a.InsertKeyFrameWithEasingFunction(1.0, phase + 360.0, &lin)?;
        a.SetDuration(TimeSpan {
            Duration: PERIOD * 10_000,
        })?;
        a.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
        v.StartAnimation(&HSTRING::from("RotationAngleInDegrees"), &a)
    };
    let _ = go();
}

fn compact_charging(p: &mut Painter, c: &ContainerVisual, f: Frame, d: &Data) {
    let cy = f.h / 2.0;
    let th = p.px(13.0) * 1.3;
    p.text(
        c,
        tr("Charging"),
        f.x0 + p.px(16.0),
        cy - th / 2.0,
        12.5,
        500,
        WHITE,
        0.85,
        Anchor::Left,
        f.w / 2.0,
    );
    let pct = d
        .battery
        .map_or(String::new(), |(b, _)| format!("\u{26A1} {b}%"));
    p.text(
        c,
        &pct,
        f.x0 + f.w - p.px(16.0),
        cy - th / 2.0,
        13.0,
        600,
        GREEN,
        1.0,
        Anchor::Right,
        f.w / 2.0,
    );
}

fn play(
    p: &mut Painter,
    c: &ContainerVisual,
    f: Frame,
    d: &Data,
    regions: &mut Vec<Region>,
    live: &mut Live,
) {
    let (pad, gap) = (p.px(14.0), p.px(10.0));
    let (top, bottom) = (p.px(48.0), f.h - pad);
    let h = bottom - top;
    let mw = p.px(230.0);
    let lw = f.w - 2.0 * pad - mw - gap;
    let (mx, lx) = (f.x0 + pad, f.x0 + pad + mw + gap);
    match &d.media {
        Some(m) => music_card(p, c, mx, top, mw, h, m, regions, live),
        None => {
            card(p, c, mx, top, mw, h);
            p.sym(
                c,
                Sym::Note,
                mx + mw / 2.0,
                top + h / 2.0 - p.px(14.0),
                26.0,
                WHITE,
                0.35,
            );
            p.text(
                c,
                tr("Not Playing"),
                mx + mw / 2.0,
                top + h / 2.0 + p.px(8.0),
                12.5,
                500,
                WHITE,
                0.6,
                Anchor::Center,
                mw - p.px(20.0),
            );
        }
    }
    lyrics_flow(
        p,
        c,
        lx,
        top,
        lw,
        h,
        d,
        live,
        Flow {
            size: 17.0,
            pad: 16.0,
            anchor: 0.30,
            card: true,
        },
    );
}

#[derive(Clone, Copy)]
struct Flow {
    size: f32,
    pad: f32,
    anchor: f32,
    card: bool,
}

#[allow(clippy::too_many_arguments)]
fn lyrics_flow(
    p: &mut Painter,
    c: &ContainerVisual,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    d: &Data,
    live: &mut Live,
    fl: Flow,
) {
    if fl.card {
        card(p, c, x, y, w, h);
    }
    let ly = &d.lyrics;
    let note = match ly.lines {
        Some(l) if !l.synced => tr("Unsynced lyrics"),
        Some(_) if ly.lrclib => "LRCLIB",
        _ => "",
    };
    let center_msg = |p: &mut Painter, s: &str| {
        p.text(
            c,
            s,
            x + w / 2.0,
            y + h / 2.0 - p.px(8.0),
            13.0,
            600,
            WHITE,
            0.45,
            Anchor::Center,
            w - p.px(20.0),
        );
    };
    let Some(l) = ly.lines else {
        match (ly.state, d.media.is_some()) {
            (LyrState::Loading, _) => center_msg(p, tr("Looking for lyrics\u{2026}")),
            (_, true) => center_msg(p, tr("No lyrics available")),
            _ => center_msg(p, tr("Lyrics appear here while a song plays.")),
        }
        return;
    };
    let go = || -> windows_core::Result<(ContainerVisual, ContainerVisual)> {
        let frame = p.comp.CreateContainerVisual()?;
        frame.SetOffset(Vector3 { X: x, Y: y, Z: 0.0 })?;
        frame.SetSize(windows_numerics::Vector2 { X: w, Y: h })?;
        frame.SetClip(&p.comp.CreateInsetClip()?)?;
        c.Children()?.InsertAtTop(&frame)?;
        let scroll = p.comp.CreateContainerVisual()?;
        scroll.SetSize(windows_numerics::Vector2 { X: w, Y: h })?;
        frame.Children()?.InsertAtTop(&scroll)?;
        Ok((frame, scroll))
    };
    let Ok((frame, sc)) = go() else { return };
    let (pad, size) = (p.px(fl.pad), fl.size);
    let line_h = p.px(size) * 1.28;
    let gap = p.px(size * 0.53);
    let maxw = w - 2.0 * pad;
    let blocks = |p: &Painter, text: &str| -> Vec<String> {
        let t = if text.is_empty() { "\u{266A}" } else { text };
        azr_core::notch::typeset::wrap(t, maxw, 3, |s| p.measure(s, size, 700))
    };
    if l.synced {
        let active = l.index_at(ly.pos_ms);
        let center = active.unwrap_or(0);
        let ya = h * fl.anchor;
        let mut drawn: Vec<(usize, f32, Vec<String>)> = Vec::new();
        if center > 0 {
            let prev = blocks(p, &l.lines[center - 1].text);
            let hp = prev.len() as f32 * line_h;
            live.lyric_shift = hp + gap;
            drawn.push((center - 1, ya - gap - hp, prev));
        }
        let mut yy = ya;
        for i in center..l.lines.len() {
            if yy > h {
                break;
            }
            let b = blocks(p, &l.lines[i].text);
            let hb = b.len() as f32 * line_h;
            drawn.push((i, yy, b));
            yy += hb + gap;
        }
        for (i, top, lines) in drawn {
            let on = active == Some(i);
            for (k, t) in lines.iter().enumerate() {
                let ty = top + k as f32 * line_h;
                if on {
                    p.text(
                        &sc,
                        t,
                        pad,
                        ty,
                        size,
                        700,
                        WHITE,
                        1.0,
                        Anchor::Left,
                        maxw + p.px(4.0),
                    );
                } else {
                    p.text_soft(
                        &sc,
                        t,
                        pad,
                        ty,
                        size,
                        700,
                        WHITE,
                        0.32,
                        (2.2 * p.dpi).round(),
                    );
                }
            }
        }
        live.lyric_scroll = Some(sc);
    } else {
        let mut yy = pad;
        for line in l.lines.iter().filter(|x| !x.text.is_empty()) {
            if yy > h {
                break;
            }
            for t in
                azr_core::notch::typeset::wrap(&line.text, maxw, 3, |s| p.measure(s, 15.0, 600))
            {
                p.text(
                    &sc,
                    &t,
                    pad,
                    yy,
                    15.0,
                    600,
                    WHITE,
                    0.8,
                    Anchor::Left,
                    maxw + p.px(4.0),
                );
                yy += p.px(15.0) * 1.28;
            }
            yy += gap * 0.6;
        }
    }
    if fl.card {
        p.text(
            &frame,
            note,
            w - p.px(12.0),
            h - p.px(18.0),
            9.5,
            500,
            WHITE,
            0.35,
            Anchor::Right,
            w / 2.0,
        );
    }
}

fn shelf_empty(p: &mut Painter, c: &ContainerVisual, f: Frame) {
    let pad = p.px(14.0);
    let (top, h) = (p.px(48.0), f.h - p.px(48.0) - pad);
    card(p, c, f.x0 + pad, top, f.w - 2.0 * pad, h);
    let cx = f.x0 + f.w / 2.0;
    p.sym(
        c,
        Sym::Plus,
        cx,
        top + h / 2.0 - p.px(16.0),
        18.0,
        WHITE,
        0.4,
    );
    p.text(
        c,
        tr("Shelf is empty"),
        cx,
        top + h / 2.0 + p.px(2.0),
        13.0,
        600,
        WHITE,
        0.8,
        Anchor::Center,
        f.w,
    );
    p.text(
        c,
        tr("Drag files onto the floating panel to keep them here."),
        cx,
        top + h / 2.0 + p.px(22.0),
        12.0,
        400,
        WHITE,
        0.5,
        Anchor::Center,
        f.w,
    );
}

fn round_button(p: &mut Painter, c: &ContainerVisual, cx: f32, cy: f32, d: f32, fill: Color) {
    p.rect(c, cx - d / 2.0, cy - d / 2.0, d, d, d / 2.0, fill);
}

fn timer(p: &mut Painter, c: &ContainerVisual, f: Frame, d: &Data, regions: &mut Vec<Region>) {
    let (pad, gap) = (p.px(14.0), p.px(10.0));
    let (top, h) = (p.px(48.0), f.h - p.px(48.0) - pad);
    let cw = (f.w - 2.0 * pad - gap) / 2.0;
    timer_card(p, c, f.x0 + pad, top, cw, h, d, regions);
    calendar_card(p, c, f.x0 + pad + cw + gap, top, cw, h, d, regions);
}

#[allow(clippy::too_many_arguments)]
fn timer_card(
    p: &mut Painter,
    c: &ContainerVisual,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    d: &Data,
    regions: &mut Vec<Region>,
) {
    card(p, c, x, y, w, h);
    let t = d.timer;
    let secs = t.remaining_secs(d.now_ms);
    let (rgb, status) = match t.phase {
        Phase::Running if secs <= 60 => (ORANGE, tr("Running")),
        Phase::Running => (WHITE, tr("Running")),
        Phase::Paused => (WHITE, tr("Paused")),
        Phase::Finished => (ORANGE, tr("Done")),
        Phase::Idle => (WHITE, tr("Ready")),
    };
    p.text(
        c,
        &format_mmss(secs),
        x + p.px(18.0),
        y + p.px(8.0),
        30.0,
        600,
        rgb,
        1.0,
        Anchor::Left,
        w * 0.7,
    );
    p.text(
        c,
        status,
        x + w - p.px(16.0),
        y + p.px(18.0),
        11.5,
        500,
        WHITE,
        0.55,
        Anchor::Right,
        w * 0.3,
    );
    let (bd, bgap) = (p.px(34.0), p.px(14.0));
    let total = 4.0 * bd + 3.0 * bgap;
    let cy = y + h - p.px(12.0) - bd / 2.0;
    let mut cx = x + (w - total) / 2.0 + bd / 2.0;
    let idle = matches!(t.phase, Phase::Idle | Phase::Finished);
    let accent = crate::prefs::accent();
    let buttons: [(Action, bool); 4] = [
        (Action::TimerMinus, idle),
        (Action::TimerToggle, true),
        (Action::TimerReset, true),
        (Action::TimerPlus, idle),
    ];
    for (a, enabled) in buttons {
        let primary = a == Action::TimerToggle;
        let fill = if primary {
            Color {
                A: 255,
                R: accent[0],
                G: accent[1],
                B: accent[2],
            }
        } else {
            white(if enabled { 30 } else { 14 })
        };
        let n0 = kids(c);
        round_button(p, c, cx, cy, bd, fill);
        let op = if enabled { 1.0 } else { 0.35 };
        match a {
            Action::TimerToggle => p.sym(
                c,
                if t.phase == Phase::Running {
                    Sym::Pause
                } else {
                    Sym::Play
                },
                cx,
                cy,
                16.0,
                WHITE,
                1.0,
            ),
            Action::TimerReset => p.sym(c, Sym::Restart, cx, cy, 15.0, WHITE, 0.9),
            Action::TimerMinus | Action::TimerPlus => {
                let th = p.px(12.0) * 1.3;
                let s = if a == Action::TimerMinus {
                    "\u{2212}5"
                } else {
                    "+5"
                };
                p.text(
                    c,
                    s,
                    cx,
                    cy - th / 2.0,
                    12.0,
                    600,
                    WHITE,
                    op,
                    Anchor::Center,
                    bd,
                );
            }
            _ => {}
        }
        if enabled {
            regions.push(Region {
                x: cx - bd / 2.0,
                y: cy - bd / 2.0,
                w: bd,
                h: bd,
                action: a,
                vis: group_since(c, n0),
                center: None,
            });
        }
        cx += bd + bgap;
    }
}

#[allow(clippy::too_many_arguments)]
fn calendar_card(
    p: &mut Painter,
    c: &ContainerVisual,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    d: &Data,
    regions: &mut Vec<Region>,
) {
    use azr_core::island::calendar::{add_days, month_short, weekday, weekday_short};
    card(p, c, x, y, w, h);
    let en = crate::prefs::get().lang == azr_core::i18n::Lang::En;
    let cal = &d.cal;
    let accent = crate::prefs::accent();
    let (sy, sm, sd) = cal.sel;
    p.text(
        c,
        month_short(sm, en),
        x + p.px(16.0),
        y + p.px(12.0),
        18.0,
        700,
        WHITE,
        1.0,
        Anchor::Left,
        p.px(60.0),
    );
    p.text(
        c,
        &sy.to_string(),
        x + p.px(16.0),
        y + p.px(36.0),
        11.0,
        500,
        WHITE,
        0.45,
        Anchor::Left,
        p.px(60.0),
    );
    let (left, right) = (x + p.px(70.0), x + w - p.px(10.0));
    let cell = (right - left) / 5.0;
    let (wy, ny, dia) = (y + p.px(10.0), y + p.px(34.0), p.px(28.0));
    for i in -2i32..=2 {
        let (yy, mm, dd) = add_days(sy, sm, sd, i);
        let cx = left + cell * (i + 2) as f32 + cell / 2.0;
        let selected = i == 0;
        let today = (yy, mm, dd) == cal.today;
        let wd = weekday_short(weekday(yy, mm, dd), en);
        let n0 = kids(c);
        p.text(
            c,
            wd,
            cx,
            wy,
            9.0,
            600,
            if selected { accent } else { WHITE },
            if selected { 1.0 } else { 0.4 },
            Anchor::Center,
            cell,
        );
        if selected {
            p.rect(
                c,
                cx - dia / 2.0,
                ny,
                dia,
                dia,
                dia / 2.0,
                Color {
                    A: 255,
                    R: accent[0],
                    G: accent[1],
                    B: accent[2],
                },
            );
        }
        let th = p.px(14.0) * 1.3;
        let (rgb, op) = if selected {
            (WHITE, 1.0)
        } else if today {
            (accent, 1.0)
        } else {
            (WHITE, 0.8)
        };
        p.text(
            c,
            &format!("{dd:02}"),
            cx,
            ny + dia / 2.0 - th / 2.0,
            14.0,
            if selected || today { 700 } else { 500 },
            rgb,
            op,
            Anchor::Center,
            cell,
        );
        if !selected {
            regions.push(Region {
                x: cx - cell / 2.0,
                y: wy,
                w: cell,
                h: ny + dia - wy,
                action: Action::CalDay(i),
                vis: group_since(c, n0),
                center: None,
            });
        }
    }
    let is_today = cal.sel == cal.today;
    let line = match &cal.events {
        Events::Loading => "\u{2026}".to_string(),
        Events::Unavailable => String::new(),
        Events::List([]) => tr(if is_today {
            "Nothing for today"
        } else {
            "No events"
        })
        .to_string(),
        Events::List(list) => {
            let e = &list[0];
            let when = match e.minute {
                Some(m) if crate::prefs::get().clock_24h => {
                    format!("{:02}.{:02}  ", m / 60, m % 60)
                }
                Some(m) => format!(
                    "{}.{:02} {}  ",
                    (m / 60 + 11) % 12 + 1,
                    m % 60,
                    if m < 720 { "AM" } else { "PM" }
                ),
                None => String::new(),
            };
            let more = if list.len() > 1 {
                format!("  +{}", list.len() - 1)
            } else {
                String::new()
            };
            format!("{when}{}{more}", e.title)
        }
    };
    if !line.is_empty() {
        let ly = y + h - p.px(26.0);
        p.sym(
            c,
            Sym::Calendar,
            x + p.px(22.0),
            ly + p.px(7.5),
            12.0,
            WHITE,
            0.55,
        );
        let maxw = w - p.px(44.0);
        let shown = p.fit(&line, 11.5, 500, maxw);
        p.text(
            c,
            &shown,
            x + p.px(34.0),
            ly,
            11.5,
            500,
            WHITE,
            0.75,
            Anchor::Left,
            maxw + p.px(4.0),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn focus_box(
    p: &Painter,
    c: &ContainerVisual,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    focused: bool,
    accent: [u8; 3],
) {
    if focused {
        let b = p.px(1.5);
        p.rect(
            c,
            x - b,
            y - b,
            w + 2.0 * b,
            h + 2.0 * b,
            r + b,
            Color {
                A: 215,
                R: accent[0],
                G: accent[1],
                B: accent[2],
            },
        );
        p.rect(
            c,
            x,
            y,
            w,
            h,
            r,
            Color {
                A: 240,
                R: 18,
                G: 18,
                B: 22,
            },
        );
    } else {
        p.rect(c, x, y, w, h, r, white(20));
    }
}

#[allow(clippy::too_many_arguments)]
fn scrollbar(
    p: &Painter,
    c: &ContainerVisual,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    total: usize,
    visible: usize,
    start: usize,
) -> Option<(SpriteVisual, f32)> {
    if total <= visible {
        return None;
    }
    let max_scroll = total - visible;
    let thumb_h = (visible as f32 / total as f32 * h).max(p.px(14.0)).min(h);
    let frac = start.min(max_scroll) as f32 / max_scroll as f32;
    let ty = y + frac * (h - thumb_h);
    p.rect(c, x, y, w, h, w / 2.0, white(20));
    let thumb = p.rect(c, x, ty, w, thumb_h, w / 2.0, white(95))?;
    Some((thumb, ty))
}

fn scroll_viewport(
    comp: &windows::UI::Composition::Compositor,
    parent: &ContainerVisual,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) -> Option<ContainerVisual> {
    let go = || -> windows_core::Result<ContainerVisual> {
        let frame = comp.CreateContainerVisual()?;
        frame.SetOffset(Vector3 { X: x, Y: y, Z: 0.0 })?;
        frame.SetSize(windows_numerics::Vector2 { X: w, Y: h })?;
        frame.SetClip(&comp.CreateInsetClip()?)?;
        parent.Children()?.InsertAtTop(&frame)?;
        let sc = comp.CreateContainerVisual()?;
        sc.SetSize(windows_numerics::Vector2 { X: w, Y: h })?;
        frame.Children()?.InsertAtTop(&sc)?;
        Ok(sc)
    };
    go().ok()
}

fn tasks(
    p: &mut Painter,
    c: &ContainerVisual,
    f: Frame,
    d: &Data,
    regions: &mut Vec<Region>,
    live: &mut Live,
) {
    let (pad, gap) = (p.px(14.0), p.px(10.0));
    let (top, h) = (p.px(48.0), f.h - p.px(48.0) - pad);
    let lw = p.px(314.0);
    let rw = f.w - 2.0 * pad - lw - gap;
    todo_card(p, c, f.x0 + pad, top, lw, h, d, regions, live);
    note_card(p, c, f.x0 + pad + lw + gap, top, rw, h, d, regions, live);
}

#[allow(clippy::too_many_arguments)]
fn todo_card(
    p: &mut Painter,
    c: &ContainerVisual,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    d: &Data,
    regions: &mut Vec<Region>,
    live: &mut Live,
) {
    card(p, c, x, y, w, h);
    let tv = &d.tasks;
    let accent = crate::prefs::accent();
    let title = tr("To-Do");
    let title_w = p.measure(title, 12.0, 600);
    p.text(
        c,
        title,
        x + p.px(14.0),
        y + p.px(7.0),
        12.0,
        600,
        WHITE,
        0.95,
        Anchor::Left,
        p.px(120.0),
    );
    if !tv.todos.is_empty() {
        let pending = tv.todos.iter().filter(|t| !t.done).count();
        p.text(
            c,
            &format!("{pending}/{}", tv.todos.len()),
            x + p.px(14.0) + title_w + p.px(8.0),
            y + p.px(8.5),
            10.5,
            600,
            WHITE,
            0.5,
            Anchor::Left,
            p.px(60.0),
        );
    }

    let focused = tv.editing == Some(EditTarget::TodoInput);
    let done_count = tv.todos.iter().filter(|t| t.done).count();
    if done_count > 0 {
        let lbl = tr("Clear done");
        let cw = p.measure(lbl, 11.0, 600) + p.px(4.0);
        p.text(
            c,
            lbl,
            x + w - p.px(14.0),
            y + p.px(8.0),
            11.0,
            600,
            accent,
            0.95,
            Anchor::Right,
            cw + p.px(4.0),
        );
        regions.push(Region {
            x: x + w - p.px(14.0) - cw - p.px(6.0),
            y: y + p.px(2.0),
            w: cw + p.px(12.0),
            h: p.px(24.0),
            action: Action::TodoClearDone,
            vis: None,
            center: None,
        });
    } else if focused {
        p.text(
            c,
            tr("Enter to add"),
            x + w - p.px(14.0),
            y + p.px(8.5),
            10.5,
            500,
            WHITE,
            0.45,
            Anchor::Right,
            p.px(120.0),
        );
    }

    let (ix, iy, iw, ih) = (x + p.px(10.0), y + p.px(31.0), w - p.px(20.0), p.px(26.0));
    focus_box(p, c, ix, iy, iw, ih, p.px(9.0), focused, accent);
    p.sym(
        c,
        Sym::Plus,
        ix + p.px(13.0),
        iy + ih / 2.0,
        11.0,
        WHITE,
        if focused { 0.9 } else { 0.55 },
    );
    let tx = ix + p.px(24.0);
    let max_tw = iw - p.px(34.0);
    let th = p.px(11.5) * 1.3;
    let ty = iy + ih / 2.0 - th / 2.0;
    let caret_dx = if tv.draft.is_empty() {
        p.text(
            c,
            tr("Add a task\u{2026}"),
            tx,
            ty,
            11.5,
            500,
            WHITE,
            if focused { 0.35 } else { 0.5 },
            Anchor::Left,
            max_tw,
        );
        0.0
    } else {
        let shown = azr_core::notch::notes::tail_fit(tv.draft, max_tw, |s| p.measure(s, 11.5, 500));
        p.text(
            c,
            &shown,
            tx,
            ty,
            11.5,
            500,
            WHITE,
            0.95,
            Anchor::Left,
            max_tw + p.px(2.0),
        );
        p.measure(&shown, 11.5, 500)
    };
    if focused {
        p.rect(
            c,
            tx + caret_dx.min(max_tw) + p.px(1.5),
            iy + p.px(6.0),
            p.px(1.5),
            p.px(14.0),
            p.px(0.75),
            Color {
                A: 255,
                R: accent[0],
                G: accent[1],
                B: accent[2],
            },
        );
    }
    regions.push(Region {
        x: ix,
        y: iy,
        w: iw,
        h: ih,
        action: Action::TodoInput,
        vis: None,
        center: None,
    });

    let (list_y, rh) = (y + p.px(63.0), p.px(27.0));
    if tv.todos.is_empty() {
        p.text(
            c,
            tr("No tasks yet"),
            x + w / 2.0,
            list_y + p.px(32.0),
            12.0,
            500,
            WHITE,
            0.45,
            Anchor::Center,
            iw,
        );
        return;
    }

    let max_scroll = tv.todos.len().saturating_sub(VISIBLE_TODOS);
    let start = tv.todo_scroll.min(max_scroll);
    let has_bar = tv.todos.len() > VISIBLE_TODOS;
    let row_w = if has_bar { iw - p.px(8.0) } else { iw };
    let cb = p.px(15.0);
    let row_th = p.px(12.0) * 1.3;
    let vp_x = x + p.px(10.0);
    let vp_h = VISIBLE_TODOS as f32 * rh;
    let Some(sc) = scroll_viewport(&p.comp, c, vp_x, list_y, row_w, vp_h) else {
        return;
    };

    let from = start.saturating_sub(1);
    let to = (start + VISIBLE_TODOS + 1).min(tv.todos.len());
    for (idx, item) in tv.todos.iter().enumerate().take(to).skip(from) {
        let local_ry = (idx as isize - start as isize) as f32 * rh;
        let win_ry = list_y + local_ry;
        let local_cx = p.px(4.0);
        let local_cy = local_ry + (rh - cb) / 2.0;
        let in_view = idx >= start && idx < start + VISIBLE_TODOS;
        let n0_cb = kids(&sc);
        if item.done {
            p.rect(
                &sc,
                local_cx,
                local_cy,
                cb,
                cb,
                p.px(4.5),
                Color {
                    A: 235,
                    R: GREEN[0],
                    G: GREEN[1],
                    B: GREEN[2],
                },
            );
            p.sym(
                &sc,
                Sym::Check,
                local_cx + cb / 2.0,
                local_cy + cb / 2.0,
                9.5,
                WHITE,
                1.0,
            );
        } else {
            let t = p.px(1.5);
            p.rect(&sc, local_cx, local_cy, cb, cb, p.px(4.5), white(95));
            p.rect(
                &sc,
                local_cx + t,
                local_cy + t,
                cb - 2.0 * t,
                cb - 2.0 * t,
                p.px(3.2),
                Color {
                    A: 245,
                    R: 22,
                    G: 22,
                    B: 26,
                },
            );
        }
        if in_view {
            if let Some(cb_vis) = group_since(&sc, n0_cb) {
                live.todo_checks
                    .push((idx, cb_vis, local_cx + cb / 2.0, local_cy + cb / 2.0));
            }
        }

        let local_del_cx = row_w - p.px(14.0);
        let local_del_cy = local_ry + rh / 2.0;
        let n0 = kids(&sc);
        p.sym(
            &sc,
            Sym::XCircle,
            local_del_cx,
            local_del_cy,
            13.0,
            WHITE,
            0.45,
        );
        let del_vis = in_view.then(|| group_since(&sc, n0)).flatten();
        if in_view {
            regions.push(Region {
                x: vp_x + local_del_cx - p.px(12.0),
                y: win_ry,
                w: p.px(24.0),
                h: rh,
                action: Action::TodoDelete(idx),
                vis: del_vis,
                center: Some((local_del_cx, local_del_cy)),
            });
        }

        let local_text_x = p.px(26.0);
        let max_text_w = (local_del_cx - p.px(14.0)) - local_text_x;
        let weight = if item.done { 400 } else { 500 };
        let shown = p.fit(&item.text, 12.0, weight, max_text_w);
        p.text(
            &sc,
            &shown,
            local_text_x,
            local_ry + rh / 2.0 - row_th / 2.0,
            12.0,
            weight,
            WHITE,
            if item.done { 0.42 } else { 0.92 },
            Anchor::Left,
            max_text_w + p.px(2.0),
        );
        if item.done && !shown.is_empty() {
            let line_w = p.measure(&shown, 12.0, weight).min(max_text_w);
            p.rect(
                &sc,
                local_text_x,
                local_ry + rh / 2.0,
                line_w,
                p.px(1.2),
                0.0,
                white(110),
            );
        }

        if in_view {
            regions.push(Region {
                x: vp_x,
                y: win_ry,
                w: local_del_cx - p.px(13.0),
                h: rh,
                action: Action::TodoToggle(idx),
                vis: None,
                center: None,
            });
        }
    }

    live.todo_scroll = Some(sc);
    live.todo_stride = rh;
    if let Some((thumb, ty)) = scrollbar(
        p,
        c,
        x + w - p.px(10.0),
        list_y + p.px(2.0),
        p.px(2.5),
        vp_h - p.px(4.0),
        tv.todos.len(),
        VISIBLE_TODOS,
        start,
    ) {
        live.todo_thumb = Some(thumb);
        live.todo_thumb_y = Some(ty);
    }
}

#[allow(clippy::too_many_arguments)]
fn note_card(
    p: &mut Painter,
    c: &ContainerVisual,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    d: &Data,
    regions: &mut Vec<Region>,
    live: &mut Live,
) {
    card(p, c, x, y, w, h);
    let tv = &d.tasks;
    let accent = crate::prefs::accent();
    let focused = tv.editing == Some(EditTarget::Note);
    p.text(
        c,
        tr("Notes"),
        x + p.px(14.0),
        y + p.px(7.0),
        12.0,
        600,
        WHITE,
        0.95,
        Anchor::Left,
        p.px(100.0),
    );
    if focused {
        p.text(
            c,
            tr("Esc to finish"),
            x + w - p.px(14.0),
            y + p.px(8.5),
            10.5,
            600,
            accent,
            0.9,
            Anchor::Right,
            p.px(120.0),
        );
    } else if !tv.note.is_empty() {
        let lbl = tr("Clear");
        let cw = p.measure(lbl, 11.0, 600) + p.px(4.0);
        p.text(
            c,
            lbl,
            x + w - p.px(14.0),
            y + p.px(8.0),
            11.0,
            600,
            accent,
            0.95,
            Anchor::Right,
            cw + p.px(4.0),
        );
        regions.push(Region {
            x: x + w - p.px(14.0) - cw - p.px(6.0),
            y: y + p.px(2.0),
            w: cw + p.px(12.0),
            h: p.px(24.0),
            action: Action::NoteClear,
            vis: None,
            center: None,
        });
    }

    let (bx, by, bw, bh) = (x + p.px(10.0), y + p.px(31.0), w - p.px(20.0), p.px(109.0));
    focus_box(p, c, bx, by, bw, bh, p.px(10.0), focused, accent);
    regions.push(Region {
        x: bx,
        y: by,
        w: bw,
        h: bh,
        action: Action::NoteFocus,
        vis: None,
        center: None,
    });

    let tx = bx + p.px(10.0);
    let max_tw = p.px(NOTE_TEXT_MAX_W_DP);
    let pad_y = p.px(8.0);
    let line_h = p.px(15.5);

    if tv.note.is_empty() && !focused {
        p.text(
            c,
            tr("Write a note\u{2026}"),
            tx,
            by + pad_y,
            11.5,
            500,
            WHITE,
            0.45,
            Anchor::Left,
            max_tw,
        );
        return;
    }

    let lines = azr_core::notch::notes::wrap_note(tv.note, max_tw, |s| p.measure(s, 11.5, 500));
    let max_scroll = lines.len().saturating_sub(VISIBLE_NOTE_LINES);
    let start = if focused {
        max_scroll
    } else {
        tv.note_scroll.min(max_scroll)
    };
    let vp_h = VISIBLE_NOTE_LINES as f32 * line_h;
    let Some(sc) = scroll_viewport(&p.comp, c, tx, by + pad_y, max_tw + p.px(6.0), vp_h) else {
        return;
    };
    let from = start.saturating_sub(1);
    let to = (start + VISIBLE_NOTE_LINES + 1).min(lines.len());
    for (line_idx, line) in lines.iter().enumerate().take(to).skip(from) {
        let local_ly = (line_idx as isize - start as isize) as f32 * line_h;
        let line_w = if line.is_empty() {
            0.0
        } else {
            p.text(
                &sc,
                line,
                0.0,
                local_ly,
                11.5,
                500,
                WHITE,
                0.92,
                Anchor::Left,
                max_tw + p.px(4.0),
            );
            p.measure(line, 11.5, 500)
        };
        if focused && line_idx + 1 == lines.len() {
            p.rect(
                &sc,
                line_w.min(max_tw) + p.px(1.5),
                local_ly + p.px(1.5),
                p.px(1.5),
                p.px(13.0),
                p.px(0.75),
                Color {
                    A: 255,
                    R: accent[0],
                    G: accent[1],
                    B: accent[2],
                },
            );
        }
    }

    live.note_scroll = Some(sc);
    live.note_stride = line_h;
    if let Some((thumb, ty)) = scrollbar(
        p,
        c,
        bx + bw - p.px(5.0),
        by + p.px(6.0),
        p.px(2.5),
        bh - p.px(12.0),
        lines.len(),
        VISIBLE_NOTE_LINES,
        start,
    ) {
        live.note_thumb = Some(thumb);
        live.note_thumb_y = Some(ty);
    }
}

fn compact_notif(
    p: &mut Painter,
    c: &ContainerVisual,
    f: Frame,
    d: &Data,
    regions: &mut Vec<Region>,
) {
    let Some(top) = d
        .notifs
        .items
        .iter()
        .find(|it| it.notif.unread)
        .or_else(|| d.notifs.items.first())
    else {
        return;
    };
    let cy = f.h / 2.0;
    let accent = crate::prefs::accent();
    let ix = f.x0 + p.px(12.0);
    let isz = p.px(20.0);
    match top.icon {
        Some(s) => {
            p.image(c, s, ix, cy - isz / 2.0, isz, isz, p.px(6.0));
        }
        None => {
            p.rect(
                c,
                ix,
                cy - isz / 2.0,
                isz,
                isz,
                p.px(6.0),
                Color {
                    A: 220,
                    R: accent[0],
                    G: accent[1],
                    B: accent[2],
                },
            );
            p.sym(c, Sym::Bell, ix + isz / 2.0, cy, 11.5, WHITE, 0.96);
        }
    }

    let privacy_shift = if d.privacy.0 && d.privacy.1 {
        25.0
    } else {
        18.0
    };
    let del_cx = f.x0 + f.w - p.px(privacy_shift);
    let n0 = kids(c);
    p.sym(c, Sym::XCircle, del_cx, cy, 13.0, WHITE, 0.58);
    regions.push(Region {
        x: del_cx - p.px(13.0),
        y: 0.0,
        w: p.px(26.0),
        h: f.h,
        action: Action::NotifDismissTop,
        vis: group_since(c, n0),
        center: None,
    });

    let mut right_edge = del_cx - p.px(14.0);
    if d.notifs.unread > 1 {
        let count_str = d.notifs.unread.min(99).to_string();
        let bw = (p.measure(&count_str, 10.0, 700) + p.px(10.0)).max(p.px(18.0));
        let bh = p.px(16.0);
        let bx = right_edge - bw;
        p.rect(
            c,
            bx,
            cy - bh / 2.0,
            bw,
            bh,
            bh / 2.0,
            Color {
                A: 235,
                R: accent[0],
                G: accent[1],
                B: accent[2],
            },
        );
        let bth = p.px(10.0) * 1.3;
        p.text(
            c,
            &count_str,
            bx + bw / 2.0,
            cy - bth / 2.0,
            10.0,
            700,
            WHITE,
            1.0,
            Anchor::Center,
            bw,
        );
        right_edge = bx - p.px(8.0);
    }

    let tx = ix + isz + p.px(9.0);
    let max_tw = (right_edge - tx).max(p.px(24.0));
    let headline = if top.notif.title.is_empty() {
        top.notif.app_name.clone()
    } else if top.notif.app_name.is_empty() {
        top.notif.title.clone()
    } else {
        format!("{} \u{00B7} {}", top.notif.app_name, top.notif.title)
    };
    let shown = p.fit(&headline, 12.0, 600, max_tw);
    let th = p.px(12.0) * 1.3;
    p.text(
        c,
        &shown,
        tx,
        cy - th / 2.0,
        12.0,
        600,
        WHITE,
        0.96,
        Anchor::Left,
        max_tw + p.px(2.0),
    );
}

fn notif_tab(
    p: &mut Painter,
    c: &ContainerVisual,
    f: Frame,
    d: &Data,
    regions: &mut Vec<Region>,
    live: &mut Live,
) {
    let pad = p.px(14.0);
    let (top, h) = (p.px(48.0), f.h - p.px(48.0) - pad);
    let (x0, w) = (f.x0 + pad, f.w - 2.0 * pad);
    card(p, c, x0, top, w, h);

    let nv = &d.notifs;
    let accent = crate::prefs::accent();
    let title = tr("Notifications");
    let title_w = p.measure(title, 12.0, 600);
    p.text(
        c,
        title,
        x0 + p.px(14.0),
        top + p.px(7.0),
        12.0,
        600,
        WHITE,
        0.95,
        Anchor::Left,
        p.px(180.0),
    );
    if !nv.items.is_empty() {
        p.text(
            c,
            &format!("{}", nv.items.len()),
            x0 + p.px(14.0) + title_w + p.px(8.0),
            top + p.px(8.5),
            10.5,
            600,
            WHITE,
            0.5,
            Anchor::Left,
            p.px(50.0),
        );
        let clear = tr("Clear");
        let cw = p.measure(clear, 11.0, 600) + p.px(4.0);
        p.text(
            c,
            clear,
            x0 + w - p.px(14.0),
            top + p.px(8.0),
            11.0,
            600,
            accent,
            0.95,
            Anchor::Right,
            cw + p.px(4.0),
        );
        regions.push(Region {
            x: x0 + w - p.px(14.0) - cw - p.px(6.0),
            y: top + p.px(2.0),
            w: cw + p.px(12.0),
            h: p.px(24.0),
            action: Action::NotifClear,
            vis: None,
            center: None,
        });
    }

    if nv.items.is_empty() {
        let cx = x0 + w / 2.0;
        p.sym(
            c,
            Sym::Bell,
            cx,
            top + h / 2.0 - p.px(16.0),
            20.0,
            WHITE,
            0.38,
        );
        p.text(
            c,
            tr("No notifications"),
            cx,
            top + h / 2.0 + p.px(2.0),
            13.0,
            600,
            WHITE,
            0.8,
            Anchor::Center,
            w,
        );
        p.text(
            c,
            tr("New Windows notifications appear here until dismissed."),
            cx,
            top + h / 2.0 + p.px(22.0),
            11.5,
            400,
            WHITE,
            0.5,
            Anchor::Center,
            w - p.px(24.0),
        );
        return;
    }

    let max_scroll = nv.items.len().saturating_sub(VISIBLE_NOTIFS);
    let start = nv.scroll.min(max_scroll);
    let has_bar = nv.items.len() > VISIBLE_NOTIFS;
    let list_x = x0 + p.px(10.0);
    let list_y = top + p.px(32.0);
    let row_w = w - p.px(20.0) - if has_bar { p.px(8.0) } else { 0.0 };
    let (row_h, gap) = (p.px(54.0), p.px(4.0));
    let stride = row_h + gap;
    let vp_h = VISIBLE_NOTIFS as f32 * row_h + (VISIBLE_NOTIFS - 1) as f32 * gap;
    let Some(sc) = scroll_viewport(&p.comp, c, list_x, list_y, row_w, vp_h) else {
        return;
    };
    let isz = p.px(28.0);

    let from = start.saturating_sub(1);
    let to = (start + VISIBLE_NOTIFS + 1).min(nv.items.len());
    for (idx, item) in nv.items.iter().enumerate().take(to).skip(from) {
        let local_ry = (idx as isize - start as isize) as f32 * stride;
        let win_ry = list_y + local_ry;
        let in_view = idx >= start && idx < start + VISIBLE_NOTIFS;
        p.rect(&sc, 0.0, local_ry, row_w, row_h, p.px(12.0), white(12));
        if item.notif.unread {
            let dot = p.px(4.5);
            p.rect(
                &sc,
                p.px(6.5),
                local_ry + row_h / 2.0 - dot / 2.0,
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
        }

        let local_ix = p.px(15.0);
        let local_iy = local_ry + (row_h - isz) / 2.0;
        match item.icon {
            Some(s) => {
                p.image(&sc, s, local_ix, local_iy, isz, isz, p.px(7.0));
            }
            None => {
                p.rect(&sc, local_ix, local_iy, isz, isz, p.px(7.0), white(24));
                p.sym(
                    &sc,
                    Sym::Bell,
                    local_ix + isz / 2.0,
                    local_iy + isz / 2.0,
                    14.0,
                    WHITE,
                    0.82,
                );
            }
        }

        let local_del_cx = row_w - p.px(16.0);
        let local_del_cy = local_ry + row_h / 2.0;
        let n0 = kids(&sc);
        p.sym(
            &sc,
            Sym::XCircle,
            local_del_cx,
            local_del_cy,
            13.0,
            WHITE,
            0.48,
        );
        let del_vis = in_view.then(|| group_since(&sc, n0)).flatten();
        if in_view {
            regions.push(Region {
                x: list_x + local_del_cx - p.px(12.0),
                y: win_ry,
                w: p.px(24.0),
                h: row_h,
                action: Action::NotifDismiss(idx),
                vis: del_vis,
                center: Some((local_del_cx, local_del_cy)),
            });
        }

        let local_tx = local_ix + isz + p.px(10.0);
        let max_tw = (local_del_cx - p.px(14.0)) - local_tx;
        let time_w = if item.notif.time_label.is_empty() {
            0.0
        } else {
            p.text(
                &sc,
                &item.notif.time_label,
                local_tx + max_tw,
                local_ry + p.px(5.5),
                10.0,
                500,
                WHITE,
                0.45,
                Anchor::Right,
                p.px(52.0),
            );
            p.measure(&item.notif.time_label, 10.0, 500) + p.px(8.0)
        };
        let app_max_w = (max_tw - time_w).max(p.px(40.0));
        let app_shown = p.fit(&item.notif.app_name, 10.5, 600, app_max_w);
        p.text(
            &sc,
            &app_shown,
            local_tx,
            local_ry + p.px(5.0),
            10.5,
            600,
            WHITE,
            0.58,
            Anchor::Left,
            app_max_w + p.px(2.0),
        );

        let title_shown = p.fit(&item.notif.title, 12.0, 600, max_tw);
        p.text(
            &sc,
            &title_shown,
            local_tx,
            local_ry + p.px(19.5),
            12.0,
            600,
            WHITE,
            0.96,
            Anchor::Left,
            max_tw + p.px(2.0),
        );

        if !item.notif.body.is_empty() {
            let body_shown = p.fit(&item.notif.body, 11.0, 400, max_tw);
            p.text(
                &sc,
                &body_shown,
                local_tx,
                local_ry + p.px(35.0),
                11.0,
                400,
                WHITE,
                0.66,
                Anchor::Left,
                max_tw + p.px(2.0),
            );
        }
    }

    live.notif_scroll = Some(sc);
    live.notif_stride = stride;
    if let Some((thumb, ty)) = scrollbar(
        p,
        c,
        x0 + w - p.px(10.0),
        list_y + p.px(2.0),
        p.px(2.5),
        vp_h - p.px(4.0),
        nv.items.len(),
        VISIBLE_NOTIFS,
        start,
    ) {
        live.notif_thumb = Some(thumb);
        live.notif_thumb_y = Some(ty);
    }
}
