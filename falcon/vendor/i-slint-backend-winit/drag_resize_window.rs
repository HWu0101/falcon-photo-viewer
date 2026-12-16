// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

// cSpell: ignore xdir ydir
use winit::window::{CursorIcon, ResizeDirection};

pub fn handle_cursor_move_for_resize(
    window: &winit::window::Window,
    position: winit::dpi::PhysicalPosition<f64>,
    current_direction: Option<ResizeDirection>,
    border_size: f64,
) -> Option<ResizeDirection> {
    if !window.is_decorated() && window.is_resizable() {
        let location = falcon_resize_direction(window.inner_size(), position, border_size, window.scale_factor());

        if current_direction != location {
            window.set_cursor(resize_direction_cursor_icon(location));
        }

        return location;
    }

    None
}

pub fn handle_resize(window: &winit::window::Window, direction: Option<ResizeDirection>) {
    if let Some(dir) = direction {
        let _ = window.drag_resize_window(dir);
    }
}

// Falcon patch (27 November 2026, EDGES): THE RESIZE ZONE'S HOLE. The app may name one rectangle of the window
// (logical px, the window's coordinates) where the borderless window's resize zone does not apply: a pointer there gets
// no resize cursor, and a left press there reaches the app as a press instead of starting a resize. Falcon names the
// Library's scroll bar, which lies in the zone. The top and bottom bands of the zone (the corners included) are never in
// the hole: there a press keeps resizing the window. Upstream's zone is unchanged everywhere else. Set on the thread that
// runs the event loop (Falcon's draw callback); `None` (the start) is no hole.
std::thread_local! {
    static FALCON_RESIZE_HOLE: std::cell::Cell<Option<[f64; 4]>> = const { std::cell::Cell::new(None) };
}

/// Names the hole (`[x, y, width, height]`, logical px in the window) or removes it (`None`).
pub fn falcon_set_resize_hole(hole: Option<[f64; 4]>) {
    FALCON_RESIZE_HOLE.with(|h| h.set(hole));
}

/// The resize direction a pointer at `position` (physical px) gets: upstream's zone of `border_size`, less the hole
/// (compared in logical px, `scale` physical px to one) outside the zone's top and bottom bands (upstream's own tests,
/// in physical px), so the corners always resize.
pub fn falcon_resize_direction(
    win_size: winit::dpi::PhysicalSize<u32>,
    position: winit::dpi::PhysicalPosition<f64>,
    border_size: f64,
    scale: f64,
) -> Option<ResizeDirection> {
    let (x, y) = (position.x / scale, position.y / scale);
    let band = position.y < border_size || position.y > win_size.height as f64 - border_size;
    if !band && FALCON_RESIZE_HOLE.with(|h| h.get()).is_some_and(|[hx, hy, hw, hh]| x >= hx && x < hx + hw && y >= hy && y < hy + hh) {
        return None;
    }
    get_resize_direction(win_size, position, border_size)
}

/// Get the cursor icon that corresponds to the resize direction.
fn resize_direction_cursor_icon(resize_direction: Option<ResizeDirection>) -> CursorIcon {
    match resize_direction {
        Some(resize_direction) => match resize_direction {
            ResizeDirection::East => CursorIcon::EResize,
            ResizeDirection::North => CursorIcon::NResize,
            ResizeDirection::NorthEast => CursorIcon::NeResize,
            ResizeDirection::NorthWest => CursorIcon::NwResize,
            ResizeDirection::South => CursorIcon::SResize,
            ResizeDirection::SouthEast => CursorIcon::SeResize,
            ResizeDirection::SouthWest => CursorIcon::SwResize,
            ResizeDirection::West => CursorIcon::WResize,
        },
        None => CursorIcon::Default,
    }
}

fn get_resize_direction(
    win_size: winit::dpi::PhysicalSize<u32>,
    position: winit::dpi::PhysicalPosition<f64>,
    border_size: f64,
) -> Option<ResizeDirection> {
    enum X {
        West,
        East,
        Default,
    }

    enum Y {
        North,
        South,
        Default,
    }

    let xdir = if position.x < border_size {
        X::West
    } else if position.x > (win_size.width as f64 - border_size) {
        X::East
    } else {
        X::Default
    };

    let ydir = if position.y < border_size {
        Y::North
    } else if position.y > (win_size.height as f64 - border_size) {
        Y::South
    } else {
        Y::Default
    };

    Some(match (xdir, ydir) {
        (X::West, Y::North) => ResizeDirection::NorthWest,
        (X::West, Y::South) => ResizeDirection::SouthWest,
        (X::West, Y::Default) => ResizeDirection::West,

        (X::East, Y::North) => ResizeDirection::NorthEast,
        (X::East, Y::South) => ResizeDirection::SouthEast,
        (X::East, Y::Default) => ResizeDirection::East,

        (X::Default, Y::North) => ResizeDirection::North,
        (X::Default, Y::South) => ResizeDirection::South,
        (X::Default, Y::Default) => return None,
    })
}
