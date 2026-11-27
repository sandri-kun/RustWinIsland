use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use winisland_plugin_api::sdk::{
    CallbackResource, DrawListBuilder, Error, Event, Host, Rect, Rgba, Size, Surface, TextStyle,
};
use winisland_plugin_api::*;

const MAX_ITEMS: usize = 64;
const MAX_TEXT_BYTES: usize = 4 * 1024 * 1024;
const INSET: f32 = 24.0;
const LIST_TOP: f32 = 66.0;
const ROW_HEIGHT: f32 = 44.0;
const FOOTER_HEIGHT: f32 = 34.0;

pub fn descriptor() -> PluginDescriptorV2 {
    PluginDescriptorV2 {
        struct_size: std::mem::size_of::<PluginDescriptorV2>() as u32,
        abi_version: ABI_VERSION_2,
        capabilities: CAP_SURFACE | CAP_INPUT | CAP_EVENTS | CAP_TEXT | CAP_SYSTEM | CAP_DRAG_DROP,
        metadata: PluginMetadataC::new(
            "winisland-shelf",
            "Shelf",
            env!("CARGO_PKG_VERSION"),
            "WinIsland",
            "Temporary shelf for dragging files, text, and links between applications.",
        ),
        create: Some(create),
        shutdown: Some(shutdown),
        destroy: Some(destroy),
        on_tick: Some(tick),
    }
}

struct Item {
    id: u64,
    kind: u32,
    value: String,
}

enum Notice {
    Full,
    DragFailed,
}

#[derive(Default)]
struct State {
    items: Vec<Item>,
    next_id: u64,
    scroll: usize,
    hovering: bool,
    hover: Option<u64>,
    pressed: Option<(u64, (f32, f32))>,
    pending: Option<u64>,
    message: Option<Notice>,
}

struct Target {
    host: Host,
    page: Surface,
}
struct Shelf {
    target: Arc<Target>,
    state: Arc<Mutex<State>>,
    callbacks: Vec<CallbackResource>,
}

impl Shelf {
    fn new(host: Host) -> Result<Self, Error> {
        let language = host.system()?.current_language()?;
        let page = host.surfaces()?.create(SurfaceSpecV2 {
            kind: SURFACE_PAGE,
            flags: SURFACE_ENABLED,
            width: 360.0,
            height: 200.0,
            key: str_to_fixed("shelf"),
            title: str_to_fixed(if language == "zh_cn" {
                "暂存架"
            } else {
                "Shelf"
            }),
            ..Default::default()
        })?;
        let target = Arc::new(Target {
            host: host.clone(),
            page,
        });
        let state = Arc::new(Mutex::new(State::default()));
        let event_target = target.clone();
        let event_state = state.clone();
        let input = host.events()?.subscribe(
            EVENT_INPUT | EVENT_RESIZE,
            target.page.id(),
            move |event| {
                if let Err(error) = handle_input(&event_target, &event_state, event) {
                    event_target
                        .host
                        .log()
                        .write(3, &format!("Shelf input failed: {error}"));
                }
            },
        )?;
        let result_target = target.clone();
        let result_state = state.clone();
        let result = host
            .events()?
            .subscribe(EVENT_RESULT, WidgetId::INVALID, move |event| {
                if let Ok(mut state) = result_state.lock()
                    && state.pending == Some(event.sequence)
                {
                    state.pending = None;
                    state.message = (event.code != 0).then_some(Notice::DragFailed);
                    result_target.page.request_redraw();
                }
            })?;
        host.set_drop_target(target.page.id())?;
        Ok(Self {
            target,
            state,
            callbacks: vec![input, result],
        })
    }
}

fn handle_input(target: &Target, state: &Mutex<State>, event: Event) -> Result<(), Error> {
    let mut state = state.lock().map_err(|_| Error::Internal)?;
    if event.kind == EVENT_RESIZE {
        target.page.request_redraw();
        return Ok(());
    }
    match event.detail {
        INPUT_DRAG_ENTER => {
            state.hovering = true;
            state.hover = None;
            state.message = None;
        }
        INPUT_DRAG_LEAVE => {
            state.hovering = false;
        }
        INPUT_DROP => {
            state.hovering = false;
            if !matches!(event.code, DROP_FILE | DROP_TEXT | DROP_LINK) {
                return Err(Error::InvalidArgument);
            }
            let value = String::from_utf8(event.data).map_err(|_| Error::InvalidText)?;
            if value.is_empty() || value.contains('\0') {
                return Err(Error::InvalidArgument);
            }
            if state
                .items
                .iter()
                .any(|item| item.kind == event.code && item.value == value)
            {
                target.page.request_redraw();
                return Ok(());
            }
            let bytes: usize = state.items.iter().map(|item| item.value.len()).sum();
            if state.items.len() >= MAX_ITEMS || bytes.saturating_add(value.len()) > MAX_TEXT_BYTES
            {
                state.message = Some(Notice::Full);
            } else {
                state.next_id = state.next_id.checked_add(1).ok_or(Error::LimitExceeded)?;
                let id = state.next_id;
                state.items.push(Item {
                    id,
                    kind: event.code,
                    value,
                });
                state.scroll = state
                    .items
                    .len()
                    .saturating_sub(visible_rows(target.page.logical_size().1));
                state.message = None;
            }
        }
        INPUT_DOWN if event.code == 1 && state.pending.is_none() => {
            if event.sequence == 1 {
                state.items.clear();
                state.scroll = 0;
                state.message = None;
            } else if event.sequence >= 2 {
                let id = event.sequence / 2;
                if event.sequence.is_multiple_of(2) {
                    state.pressed = Some((id, event.position));
                } else {
                    state.items.retain(|item| item.id != id);
                    state.scroll = state.scroll.min(
                        state
                            .items
                            .len()
                            .saturating_sub(visible_rows(target.page.logical_size().1)),
                    );
                }
            }
        }
        INPUT_MOVE => {
            if let Some((id, origin)) = state.pressed
                && (event.position.0 - origin.0).hypot(event.position.1 - origin.1) >= 6.0
            {
                state.pressed = None;
                if let Some(item) = state.items.iter().find(|item| item.id == id) {
                    let request = target
                        .host
                        .drag_item(target.page.id(), item.kind, &item.value);
                    target.host.input()?.release_capture(target.page.id())?;
                    match request {
                        Ok(sequence) => {
                            state.pending = Some(sequence);
                            state.message = None;
                        }
                        Err(error) => {
                            state.message = Some(Notice::DragFailed);
                            target
                                .host
                                .log()
                                .write(2, &format!("Cannot start shelf drag: {error}"));
                        }
                    }
                }
            }
        }
        INPUT_ENTER => {
            state.hover = Some(event.sequence);
        }
        INPUT_LEAVE => {
            if state.hover == Some(event.sequence) {
                state.hover = None;
            }
        }
        INPUT_UP | INPUT_CANCEL | INPUT_BLUR => {
            state.pressed = None;
            if event.detail != INPUT_UP {
                state.hover = None;
            }
        }
        INPUT_WHEEL => {
            let max = state
                .items
                .len()
                .saturating_sub(visible_rows(target.page.logical_size().1));
            if event.delta.1 < 0.0 {
                state.scroll = state.scroll.saturating_add(1).min(max);
            } else if event.delta.1 > 0.0 {
                state.scroll = state.scroll.saturating_sub(1);
            }
        }
        _ => {}
    }
    target.page.request_redraw();
    Ok(())
}

fn visible_rows(height: f32) -> usize {
    (((height - LIST_TOP - FOOTER_HEIGHT) / ROW_HEIGHT)
        .floor()
        .max(1.0) as usize)
        .min(MAX_ITEMS)
}

#[derive(Clone, Copy)]
enum Icon {
    Tray,
    File,
    Image,
    Text,
    Link,
}

fn draw_icon(list: &mut DrawListBuilder, icon: Icon, rect: Rect, color: Rgba) {
    list.transform([
        rect.width / 24.0,
        0.0,
        0.0,
        rect.height / 24.0,
        rect.x,
        rect.y,
    ]);
    match icon {
        Icon::Tray => {
            for (from, to) in [
                ((4.0, 10.0), (2.5, 18.0)),
                ((2.5, 18.0), (21.5, 18.0)),
                ((21.5, 18.0), (20.0, 10.0)),
                ((4.0, 10.0), (7.5, 10.0)),
                ((16.5, 10.0), (20.0, 10.0)),
                ((12.0, 3.0), (12.0, 12.0)),
                ((8.5, 8.5), (12.0, 12.0)),
                ((12.0, 12.0), (15.5, 8.5)),
            ] {
                list.stroke_line(from, to, 1.6, color);
            }
        }
        Icon::File => {
            list.stroke_round_rect(Rect::new(5.0, 2.5, 14.0, 19.0), 2.5, 1.5, color);
            list.stroke_line((9.0, 10.0), (15.0, 10.0), 1.4, color);
            list.stroke_line((9.0, 14.0), (15.0, 14.0), 1.4, color);
        }
        Icon::Image => {
            list.stroke_round_rect(Rect::new(3.0, 3.0, 18.0, 18.0), 3.0, 1.5, color);
            list.fill_circle(8.0, 8.0, 1.7, color);
            for (from, to) in [
                ((4.0, 17.0), (10.0, 11.0)),
                ((10.0, 11.0), (14.0, 15.0)),
                ((14.0, 15.0), (17.0, 12.0)),
                ((17.0, 12.0), (20.0, 15.0)),
            ] {
                list.stroke_line(from, to, 1.5, color);
            }
        }
        Icon::Text => {
            for (from, to) in [
                ((5.0, 5.0), (19.0, 5.0)),
                ((12.0, 5.0), (12.0, 19.0)),
                ((8.0, 19.0), (16.0, 19.0)),
            ] {
                list.stroke_line(from, to, 1.7, color);
            }
        }
        Icon::Link => {
            list.transform([0.707, -0.707, 0.707, 0.707, -5.0, 12.0]);
            list.stroke_round_rect(Rect::new(3.0, 8.0, 11.0, 8.0), 4.0, 1.6, color);
            list.stroke_round_rect(Rect::new(11.0, 8.0, 11.0, 8.0), 4.0, 1.6, color);
            list.pop_transform();
        }
    }
    list.pop_transform();
}

fn draw(shelf: &Shelf) -> Result<(), Error> {
    let target = &shelf.target;
    let state = shelf.state.lock().map_err(|_| Error::Internal)?;
    let (w, h) = target.page.logical_size();
    let language = target.host.system()?.current_language()?;
    let text = |en, cn| if language == "zh_cn" { cn } else { en };
    let mut list = DrawListBuilder::new(Size::new(w, h));
    let accent = Rgba::from_argb(0xff7c_b5ff);
    let muted = Rgba::from_argb(0xff8e_939e);
    let secondary = Rgba::from_argb(0xffb5_b8c0);
    let warning = Rgba::from_argb(0xffff_9f0a);
    let content_w = (w - INSET * 2.0).max(1.0);
    let mut label_style = TextStyle::default_at(12.0);
    label_style.ellipsis = true;
    let mut small_style = TextStyle::default_at(10.5);
    small_style.ellipsis = true;
    let mut centered = small_style.clone();
    centered.align = 1;

    draw_icon(
        &mut list,
        Icon::Tray,
        Rect::new(INSET, 23.0, 20.0, 20.0),
        accent,
    );
    let mut title_style = TextStyle::default_at(15.0);
    title_style.weight = 600;
    title_style.ellipsis = true;
    let title = text("Shelf", "暂存架");
    let title_w = target
        .host
        .text()?
        .measure_style(title, &title_style)?
        .width;
    list.text(
        title,
        Rect::new(INSET + 28.0, 23.0, (content_w - 116.0).max(1.0), 22.0),
        &title_style,
        Rgba::WHITE,
    );
    let badge_x = INSET + 28.0 + title_w + 9.0;
    list.fill_round_rect(
        Rect::new(badge_x, 25.0, 27.0, 18.0),
        9.0,
        Rgba::from_argb(0x18ff_ffff),
    );
    list.text(
        &state.items.len().to_string(),
        Rect::new(badge_x, 27.0, 27.0, 15.0),
        &centered,
        if state.items.len() == MAX_ITEMS {
            warning
        } else {
            secondary
        },
    );

    let clear = Rect::new(w - INSET - 56.0, 22.0, 56.0, 25.0);
    let can_clear = !state.items.is_empty() && state.pending.is_none();
    list.fill_round_rect(
        clear,
        12.5,
        Rgba::from_argb(if can_clear && state.hover == Some(1) {
            0x28ff_ffff
        } else {
            0x12ff_ffff
        }),
    );
    let mut button_style = label_style.clone();
    button_style.align = 1;
    list.text(
        text("Clear", "清空"),
        Rect::new(clear.x, clear.y + 5.0, clear.width, 18.0),
        &button_style,
        if can_clear {
            secondary
        } else {
            muted.with_alpha(100)
        },
    );

    let mut regions = vec![InputRegionV2 {
        id: 0,
        x: INSET,
        y: LIST_TOP,
        width: content_w,
        height: (h - LIST_TOP - INSET).max(1.0),
        flags: INPUT_SCROLL | INPUT_FILES,
        ..Default::default()
    }];
    if can_clear {
        regions.push(InputRegionV2 {
            id: 1,
            x: clear.x,
            y: clear.y,
            width: clear.width,
            height: clear.height,
            flags: INPUT_POINTER,
            ..Default::default()
        });
    }
    let rows = visible_rows(h);
    let scroll = state.scroll.min(state.items.len().saturating_sub(rows));
    if state.items.is_empty() {
        let zone = Rect::new(
            INSET,
            LIST_TOP,
            content_w,
            (h - LIST_TOP - FOOTER_HEIGHT).max(40.0),
        );
        list.fill_round_rect(
            zone,
            16.0,
            accent.with_alpha(if state.hovering { 24 } else { 10 }),
        );
        list.stroke_round_rect(
            zone,
            16.0,
            1.0,
            accent.with_alpha(if state.hovering { 180 } else { 40 }),
        );
        let center_y = zone.y + zone.height / 2.0;
        let tile = Rect::new(zone.x + 16.0, center_y - 23.0, 46.0, 46.0);
        list.fill_round_rect(
            tile,
            14.0,
            accent.with_alpha(if state.hovering { 40 } else { 22 }),
        );
        draw_icon(
            &mut list,
            Icon::Tray,
            Rect::new(tile.x + 10.0, tile.y + 10.0, 26.0, 26.0),
            accent,
        );
        let mut heading = TextStyle::default_at(14.0);
        heading.weight = 600;
        heading.ellipsis = true;
        list.text(
            text(
                if state.hovering {
                    "Release to stash"
                } else {
                    "Drop to stash"
                },
                if state.hovering {
                    "松开以暂存"
                } else {
                    "拖入以暂存"
                },
            ),
            Rect::new(
                zone.x + 76.0,
                center_y - 17.0,
                (zone.width - 88.0).max(1.0),
                23.0,
            ),
            &heading,
            Rgba::WHITE,
        );
        list.text(
            text("Files, images, text & links", "文件、图片、文本和链接"),
            Rect::new(
                zone.x + 76.0,
                center_y + 7.0,
                (zone.width - 88.0).max(1.0),
                18.0,
            ),
            &small_style,
            secondary,
        );
    } else {
        for (row, item) in state.items.iter().skip(scroll).take(rows).enumerate() {
            let y = LIST_TOP + row as f32 * ROW_HEIGHT;
            let selected = state.pressed.is_some_and(|(id, _)| id == item.id);
            let hovered = state.hover == Some(item.id * 2);
            let remove_hovered = state.hover == Some(item.id * 2 + 1);
            let card = Rect::new(INSET, y, content_w, ROW_HEIGHT - 5.0);
            list.fill_round_rect(
                card,
                12.0,
                if selected {
                    accent.with_alpha(36)
                } else {
                    Rgba::from_argb(if hovered { 0x1cff_ffff } else { 0x10ff_ffff })
                },
            );
            let (icon, kind, color) = match item.kind {
                DROP_FILE => {
                    let image = std::path::Path::new(&item.value)
                        .extension()
                        .and_then(|v| v.to_str())
                        .is_some_and(|ext| {
                            [
                                "png", "jpg", "jpeg", "gif", "webp", "bmp", "avif", "heic", "tiff",
                                "svg",
                            ]
                            .iter()
                            .any(|candidate| ext.eq_ignore_ascii_case(candidate))
                        });
                    if image {
                        (
                            Icon::Image,
                            text("Image", "图片"),
                            Rgba::from_argb(0xffbf_9af7),
                        )
                    } else {
                        (Icon::File, text("File", "文件"), accent)
                    }
                }
                DROP_LINK => (
                    Icon::Link,
                    text("Link", "链接"),
                    Rgba::from_argb(0xff6d_d6ab),
                ),
                _ => (
                    Icon::Text,
                    text("Text", "文本"),
                    Rgba::from_argb(0xffff_c875),
                ),
            };
            list.fill_round_rect(
                Rect::new(INSET + 7.0, y + 5.0, 29.0, 29.0),
                9.0,
                color.with_alpha(22),
            );
            draw_icon(
                &mut list,
                icon,
                Rect::new(INSET + 12.0, y + 10.0, 19.0, 19.0),
                color,
            );
            let label = if item.kind == DROP_FILE {
                std::path::Path::new(&item.value)
                    .file_name()
                    .and_then(|v| v.to_str())
                    .unwrap_or(&item.value)
            } else {
                &item.value
            };
            let label: String = label
                .chars()
                .take(160)
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect();
            list.text(
                &label,
                Rect::new(INSET + 46.0, y + 4.0, (content_w - 85.0).max(1.0), 19.0),
                &label_style,
                Rgba::WHITE,
            );
            list.text(
                kind,
                Rect::new(INSET + 46.0, y + 23.0, (content_w - 85.0).max(1.0), 14.0),
                &small_style,
                muted,
            );
            let cx = w - INSET - 17.0;
            let cy = y + card.height / 2.0;
            list.fill_circle(
                cx,
                cy,
                10.0,
                Rgba::from_argb(if remove_hovered {
                    0x28ff_ffff
                } else {
                    0x0cff_ffff
                }),
            );
            let close_color = if remove_hovered { Rgba::WHITE } else { muted };
            list.stroke_line((cx - 2.5, cy - 2.5), (cx + 2.5, cy + 2.5), 1.2, close_color);
            list.stroke_line((cx + 2.5, cy - 2.5), (cx - 2.5, cy + 2.5), 1.2, close_color);
            // Later regions win hit testing, so rows and remove buttons override the scroll area.
            regions.push(InputRegionV2 {
                id: item.id * 2,
                x: INSET,
                y,
                width: (content_w - 34.0).max(1.0),
                height: card.height,
                flags: INPUT_POINTER | INPUT_CAPTURE_ON_PRESS,
                ..Default::default()
            });
            regions.push(InputRegionV2 {
                id: item.id * 2 + 1,
                x: w - INSET - 34.0,
                y,
                width: 34.0,
                height: card.height,
                flags: INPUT_POINTER,
                ..Default::default()
            });
        }
        if state.hovering {
            list.stroke_round_rect(
                Rect::new(
                    INSET - 4.0,
                    LIST_TOP - 4.0,
                    content_w + 8.0,
                    rows as f32 * ROW_HEIGHT + 3.0,
                ),
                16.0,
                1.2,
                accent.with_alpha(180),
            );
        }
    }
    let footer = match state.message {
        Some(Notice::Full) => text(
            "Shelf full. Remove an item to continue.",
            "暂存架已满，请先移除项目。",
        )
        .to_owned(),
        Some(Notice::DragFailed) => text(
            "Can't drag this item. Check the source file.",
            "无法拖出，请检查源文件。",
        )
        .to_owned(),
        None if state.hovering && !state.items.is_empty() => {
            text("Release to add to your shelf", "松开以添加到暂存架").to_owned()
        }
        None if state.items.is_empty() => {
            text("Kept here until WinIsland closes", "关闭 WinIsland 后清空").to_owned()
        }
        None if state.items.len() > rows => format!(
            "{}–{} / {}  ·  {}",
            scroll + 1,
            (scroll + rows).min(state.items.len()),
            state.items.len(),
            text("Scroll for more", "滚动查看更多")
        ),
        None => text("Drag an item to another app", "拖出项目到其他应用").to_owned(),
    };
    list.text(
        &footer,
        Rect::new(INSET, h - 28.0, content_w, 17.0),
        &centered,
        if state.message.is_some() {
            warning
        } else if state.hovering {
            accent
        } else {
            muted
        },
    );
    target
        .host
        .input()?
        .set_regions(target.page.id(), &regions)?;
    target.page.submit(list.finish())
}

unsafe extern "C" fn create(
    info: *const PluginCreateInfoV2,
    out: *mut PluginHandleV2,
) -> PluginStatus {
    if info.is_null() || out.is_null() {
        return PluginStatus::InvalidArgument;
    }
    // SAFETY: The host provides the readable descriptor and writable instance output.
    let info = unsafe { &*info };
    // SAFETY: The host table remains allocated through plugin shutdown and destruction.
    let host = match unsafe { Host::from_raw(info.host_api, info.plugin_token) } {
        Ok(host) => host,
        Err(_) => return PluginStatus::Internal,
    };
    match Shelf::new(host.clone()) {
        Ok(shelf) => {
            // SAFETY: out is writable and transfers the instance to the host until destroy.
            unsafe {
                *out = Box::into_raw(Box::new(shelf)).cast();
            }
            PluginStatus::Ok
        }
        Err(error) => {
            host.log()
                .write(3, &format!("Cannot create shelf: {error}"));
            PluginStatus::Internal
        }
    }
}

unsafe extern "C" fn shutdown(handle: *mut c_void) -> PluginStatus {
    if handle.is_null() {
        return PluginStatus::InvalidArgument;
    }
    // SAFETY: The host has joined the worker and owns this live instance.
    let shelf = unsafe { &mut *handle.cast::<Shelf>() };
    if let Err(error) = shelf.target.host.set_drop_target(WidgetId::INVALID) {
        shelf
            .target
            .host
            .log()
            .write(2, &format!("Cannot release shelf drop target: {error}"));
    }
    shelf.callbacks.clear();
    PluginStatus::Ok
}

unsafe extern "C" fn destroy(handle: *mut c_void) {
    if !handle.is_null() {
        // SAFETY: Successful shutdown stopped all callbacks; the host destroys this instance once.
        drop(unsafe { Box::from_raw(handle.cast::<Shelf>()) });
    }
}

unsafe extern "C" fn tick(handle: *mut c_void, _: WidgetId, _: f64) -> PluginStatus {
    if handle.is_null() {
        return PluginStatus::InvalidArgument;
    }
    // SAFETY: The host worker retains this instance until joined before shutdown.
    let shelf = unsafe { &*handle.cast::<Shelf>() };
    if let Err(error) = draw(shelf) {
        shelf
            .target
            .host
            .log()
            .write(3, &format!("Shelf drawing failed: {error}"));
    }
    PluginStatus::Ok
}
