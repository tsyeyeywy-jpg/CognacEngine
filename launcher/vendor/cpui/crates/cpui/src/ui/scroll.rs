//! Scroll areas and scrollbars, shared by `Ui::scroll`, virtual lists, tables and popups.

use super::{Kind, Response, Ui};
use crate::context::{ScrollState, across, scroll_px};
use crate::element::Content;
use crate::id::Id;
use crate::layout::Pin;
use crate::style::{Direction, Length, Style};

/// Logical pixels, as are the two below.
const BAR: f32 = 6.0;
const BAR_INSET: f32 = 2.0;
const BAR_MIN: f32 = 24.0;

/// The thumb's offset and length and the track length; `None` if the content fits.
fn thumb_of(state: &ScrollState, corner: bool) -> Option<(f32, f32, f32)> {
    let (view, extent) = (state.viewport, state.extent);
    let side = if state.horizontal {
        state.frame.w
    } else {
        state.frame.h
    };
    // With both bars shown, each stops short of the other.
    let track = side - 2.0 * BAR_INSET - if corner { BAR + BAR_INSET } else { 0.0 };
    if extent <= view || view <= 0.0 || track <= 0.0 {
        return None;
    }
    let len = (track * view / extent).max(BAR_MIN).min(track);
    let top = (track - len) * (state.offset / (extent - view)).clamp(0.0, 1.0);
    Some((top, len, track))
}

impl<'a> Ui<'a> {
    /// Returns whether the scroll area or list of `area` shows the end of its content, or all of
    /// it, as of the last layout: for example to offer a way to the newest messages when the
    /// user has scrolled away from them. An area not laid out yet is at its end.
    ///
    /// `area` is the result of [`List::show`](crate::List::show) or, for a scroll area, of
    /// [`Container::children_with_response`](crate::Container::children_with_response).
    ///
    /// # Examples
    ///
    /// ```
    /// # let messages = vec!["Started", "Waiting for approval"];
    /// # cpui::doctest::show(move |ui| {
    /// let list = ui.list(messages.len()).h(240).stick_to_end().show(|ui, row| {
    ///     ui.text(messages[row]);
    /// });
    /// if !ui.is_scrolled_to_end(&list) && ui.button("Newest").clicked() {
    ///     ui.scroll_to_end(&list);
    /// }
    /// # });
    /// ```
    pub fn is_scrolled_to_end(&self, area: &Response) -> bool {
        self.ctx.scroll.get(&area.id).is_none_or(ScrollState::at_end)
    }

    /// Scrolls the scroll area or list of `area` to the end of its content, including content
    /// added this frame. Takes effect this frame. An area that sticks to its end follows again
    /// from there.
    ///
    /// `area` is the result of [`List::show`](crate::List::show) or, for a scroll area, of
    /// [`Container::children_with_response`](crate::Container::children_with_response), this or
    /// the previous frame.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut jump = true;
    /// # cpui::doctest::show(move |ui| {
    /// let (_, log) = ui.scroll().w_fill().h(160).children_with_response(|ui| {
    ///     for n in 1..=50 {
    ///         ui.text(format_args!("Line {n}"));
    ///     }
    /// });
    /// if std::mem::take(&mut jump) {
    ///     ui.scroll_to_end(&log);
    /// }
    /// # });
    /// ```
    pub fn scroll_to_end(&mut self, area: &Response) {
        self.ctx.offset_requests.retain(|&(id, _)| id != area.id);
        // The layout of this pass takes it, and lays out again only if it moves.
        if !self.ctx.end_requests.contains(&area.id) {
            self.ctx.end_requests.push(area.id);
        }
    }

    /// Returns how far the scroll area or list of `area` is scrolled from its start, in logical
    /// pixels along its axis (down for an area scrolling [both ways](crate::Container::both_axes)),
    /// as of the last layout; 0 for an area not laid out yet. Keep it to
    /// open the area at the same place the next time with [`Self::set_scroll_offset`].
    ///
    /// `area` is the result of [`List::show`](crate::List::show) or, for a scroll area, of
    /// [`Container::children_with_response`](crate::Container::children_with_response).
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let feed = ui.list(500).h(240).show(|ui, row| {
    ///     ui.text(format_args!("Post {}", row + 1));
    /// });
    /// if ui.scroll_offset(&feed) > 0.0 && ui.button("Back to top").clicked() {
    ///     ui.set_scroll_offset(&feed, 0);
    /// }
    /// # });
    /// ```
    pub fn scroll_offset(&self, area: &Response) -> f32 {
        self.offset_of(area.id)
    }

    /// Returns how far a scroll area that scrolls [both ways](crate::Container::both_axes) is
    /// scrolled from its left, in logical pixels, as of the last layout; 0 for another area or
    /// one not laid out yet. [`Self::scroll_offset`] gives how far it is scrolled down.
    ///
    /// `area` is the result of
    /// [`Container::children_with_response`](crate::Container::children_with_response).
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let (_, sheet) = ui.scroll().both_axes().w_fill().h(160).children_with_response(|ui| {
    ///     for n in 1..=50 {
    ///         ui.text(format_args!("Row {n}")).w(800);
    ///     }
    /// });
    /// let (x, y) = (ui.scroll_offset_x(&sheet), ui.scroll_offset(&sheet));
    /// if (x, y) != (0.0, 0.0) && ui.button("Back to the top left").clicked() {
    ///     ui.set_scroll_offset_x(&sheet, 0);
    ///     ui.set_scroll_offset(&sheet, 0);
    /// }
    /// # });
    /// ```
    pub fn scroll_offset_x(&self, area: &Response) -> f32 {
        self.offset_of(across(area.id))
    }

    fn offset_of(&self, id: Id) -> f32 {
        let state = self.ctx.scroll.get(&id);
        state.map_or(0.0, |s| {
            s.offset.clamp(0.0, (s.extent - s.viewport).max(0.0))
        })
    }

    /// Scrolls the scroll area or list of `area` to `offset` logical pixels from its start along
    /// its axis (down for an area scrolling [both ways](crate::Container::both_axes)), as far as
    /// its content allows. Takes effect this frame, and stops a fling. An
    /// area that sticks to its end follows again once scrolled back there. Asked every frame, as
    /// to keep two areas in step, it lets the window idle while nothing moves.
    ///
    /// `area` is the result of [`List::show`](crate::List::show) or, for a scroll area, of
    /// [`Container::children_with_response`](crate::Container::children_with_response), this or
    /// the previous frame.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut saved = Some(480.0);
    /// # cpui::doctest::show(move |ui| {
    /// let (_, notes) = ui.scroll().w_fill().h(160).children_with_response(|ui| {
    ///     for n in 1..=50 {
    ///         ui.text(format_args!("Note {n}"));
    ///     }
    /// });
    /// // Where the user left off last time.
    /// if let Some(offset) = saved.take() {
    ///     ui.set_scroll_offset(&notes, offset);
    /// }
    /// # });
    /// ```
    pub fn set_scroll_offset(&mut self, area: &Response, offset: impl Length) {
        self.request_offset(area.id, offset.px());
    }

    /// Scrolls a scroll area that scrolls [both ways](crate::Container::both_axes) to `offset`
    /// logical pixels from its left, as far as its content allows, as
    /// [`Self::set_scroll_offset`] does down. Other areas ignore it.
    ///
    /// `area` is the result of
    /// [`Container::children_with_response`](crate::Container::children_with_response), this or
    /// the previous frame.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut saved = Some((320.0, 480.0));
    /// # cpui::doctest::show(move |ui| {
    /// let (_, sheet) = ui.scroll().both_axes().w_fill().h(160).children_with_response(|ui| {
    ///     for n in 1..=50 {
    ///         ui.text(format_args!("Row {n}")).w(800);
    ///     }
    /// });
    /// // Where the user left off last time.
    /// if let Some((x, y)) = saved.take() {
    ///     ui.set_scroll_offset_x(&sheet, x);
    ///     ui.set_scroll_offset(&sheet, y);
    /// }
    /// # });
    /// ```
    pub fn set_scroll_offset_x(&mut self, area: &Response, offset: impl Length) {
        self.request_offset(across(area.id), offset.px());
    }

    fn request_offset(&mut self, id: Id, offset: f32) {
        let requests = &mut self.ctx.offset_requests;
        requests.retain(|&(other, _)| other != id);
        requests.push((id, offset.max(0.0)));
        self.ctx.end_requests.retain(|&other| other != id);
    }

    /// A scroll area along `style`'s direction, or down and across with `both_axes`.
    pub(crate) fn scroll_area<R>(
        &mut self,
        style: Style,
        both_axes: bool,
        f: impl FnOnce(&mut Ui<'a>) -> R,
    ) -> R {
        let id = self.next_id(Kind::Scroll);
        let horizontal = !both_axes && style.direction == Direction::Row;
        let x_id = across(id);
        let overflows = |id| self.ctx.scroll.get(&id).is_some_and(ScrollState::overflows);
        let corner = both_axes && overflows(id) && overflows(x_id);
        let state = self.scroll_state(id, corner);
        let x_state = both_axes.then(|| self.scroll_state(x_id, corner));
        let node = self.open(
            Style {
                clip: true,
                ..style
            },
            Content::Box,
        );
        let px = |state: &ScrollState| scroll_px(state.offset, self.ctx.scale);
        let scroll = match (x_state, horizontal) {
            (Some(x_state), _) => (px(&x_state), px(&state)),
            (None, true) => (px(&state), 0),
            (None, false) => (0, px(&state)),
        };
        let n = &mut self.ctx.tree.nodes[node as usize];
        (n.scroll, n.both_axes) = (scroll, both_axes);
        self.ctx.scrollers.push((id, node, horizontal));
        if both_axes {
            self.ctx.scrollers.push((x_id, node, true));
        }
        let result = self.nested(id, f);
        self.scrollbar(id, state, corner);
        if let Some(x_state) = x_state {
            self.scrollbar(x_id, x_state, corner);
        }
        self.ctx.tree.close();
        result
    }

    /// Last frame's state of scroll area `id`, first applying a scrollbar drag.
    pub(super) fn scroll_state(&mut self, id: Id, corner: bool) -> ScrollState {
        let thumb = id.with("thumb");
        let ctx = &mut *self.ctx;
        let Some(state) = ctx.scroll.get_mut(&id) else {
            return ScrollState::default();
        };
        let (Some((start, len, track)), Some((x, y))) =
            (thumb_of(state, corner), ctx.input.pointer)
        else {
            return *state;
        };
        let at = if state.horizontal {
            x - state.frame.x - BAR_INSET
        } else {
            y - state.frame.y - BAR_INSET
        };
        if ctx.input.pressed && ctx.hot == Some(thumb) {
            state.grab = at - start;
        } else if ctx.active == Some(thumb) && track > len {
            let t = ((at - state.grab) / (track - len)).clamp(0.0, 1.0);
            state.offset = t * (state.extent - state.viewport);
            let dragged = *state;
            ctx.stop_scrolling(id);
            return dragged;
        }
        *state
    }

    /// Places the scrollbar of the open area `id`, shown on overflow while hovered, dragged or
    /// swiped.
    pub(super) fn scrollbar(&mut self, id: Id, state: ScrollState, corner: bool) {
        let Some((start, len, _)) = thumb_of(&state, corner) else {
            return;
        };
        let thumb = id.with("thumb");
        // Read directly rather than through `respond`: like `scroll_state`, a disabled scope
        // still scrolls.
        let ctx = &mut *self.ctx;
        let (hovered, pressed) = (ctx.hovered() == Some(thumb), ctx.active == Some(thumb));
        let shown = ctx.hot_scroll.contains(&Some(id)) || pressed || ctx.scrolls(id);
        let alpha = ctx.animate(thumb, 0, if shown { 1.0 } else { 0.0 });
        if alpha <= 0.0 {
            return;
        }
        let strength = if hovered || pressed { 0.5 } else { 0.3 };
        let color = self.ctx.theme.foreground.alpha(strength * alpha);
        let style = Style::default().bg(color).rounded(BAR / 2.0);
        let (size, pin) = if state.horizontal {
            let pin = Pin::Bottom {
                left: BAR_INSET + start,
                bottom: BAR_INSET,
            };
            ((len, BAR), pin)
        } else {
            let pin = Pin::Right {
                right: BAR_INSET,
                top: BAR_INSET + start,
            };
            ((BAR, len), pin)
        };
        let node = self.ctx.tree.pinned(style, size, pin);
        self.ctx.elements.push(Content::Box);
        self.ctx.widgets.push((thumb, node));
        self.ctx.grabbers.push(thumb);
    }
}
