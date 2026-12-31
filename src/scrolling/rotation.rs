//! View rotation: the displayed document turns clockwise by quarter turns (0, 90, 180, 270 degrees). It is session state
//! only and is never saved.
//!
//! Everything below the view works in PDF page space: page sizes, hayro, the render pool, glyph boxes, search hits and
//! link rects. This module is the one place that knows the turn. It maps points and rects between page space and the
//! screen for the current turn, and gives the displayed size of a page. Page space is PDF points with the origin at the
//! top-left of the unturned page (y down), the same space as `PageChar::rect`.

use eframe::egui;

/// Quarter turns of the displayed document, clockwise. Use `NONE` for the unturned view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ViewRotation {
    quarter_turns: u8,
}

impl ViewRotation {
    pub(crate) const NONE: Self = Self { quarter_turns: 0 };

    pub(crate) fn quarter_turns(self) -> u8 {
        self.quarter_turns
    }

    pub(crate) fn from_quarter_turns(quarter_turns: u8) -> Self {
        Self {
            quarter_turns: quarter_turns % 4,
        }
    }

    /// One quarter turn clockwise: 0 -> 90 -> 180 -> 270 -> 0.
    pub(crate) fn clockwise(self) -> Self {
        Self {
            quarter_turns: (self.quarter_turns + 1) % 4,
        }
    }

    /// True on 90 and 270 degrees, where the page's width and height swap on screen.
    pub(crate) fn swaps_axes(self) -> bool {
        self.quarter_turns % 2 == 1
    }

    /// Size of a page (PDF points, unturned) as it is oriented on screen.
    pub(crate) fn display_size(self, (width, height): (f32, f32)) -> (f32, f32) {
        if self.swaps_axes() {
            (height, width)
        } else {
            (width, height)
        }
    }

    /// Displayed size of a page drawn `width` wide. The height follows the displayed aspect ratio.
    pub(crate) fn display_size_at_width(self, pdf_size: (f32, f32), width: f32) -> (f32, f32) {
        let (display_width, display_height) = self.display_size(pdf_size);
        let height = if display_width > 0.0 {
            width * display_height / display_width
        } else {
            width
        };
        (width, height)
    }

    /// On-screen length of the page's unturned width, for a page drawn `width` wide. Page textures are rendered in page
    /// space, so this is the width they are rendered at. On 90 and 270 degrees the page's x axis runs down the screen.
    pub(crate) fn page_x_extent_at_width(self, pdf_size: (f32, f32), width: f32) -> f32 {
        let (display_width, display_height) = self.display_size_at_width(pdf_size, width);
        if self.swaps_axes() {
            display_height
        } else {
            display_width
        }
    }

    /// Page-space point of the page image's share `(x, y)` (0 to 1 each, y down). Used when a page position is given as a
    /// share of the unturned page.
    pub(crate) fn pdf_share_to_display(self, (share_x, share_y): (f32, f32)) -> (f32, f32) {
        self.local_to_display((share_x, share_y), (1.0, 1.0))
    }

    /// Displayed share back to page share; inverse of `pdf_share_to_display`.
    pub(crate) fn display_to_pdf_share(self, (share_x, share_y): (f32, f32)) -> (f32, f32) {
        self.display_to_local((share_x, share_y), (1.0, 1.0))
    }

    /// Mesh that paints a tile texture (a page-space sub-rect given as page
    /// shares `(x0, y0, x1, y1)`) over the part of `rect` it covers, turned by
    /// this rotation. The base page mesh is the special case of full shares.
    pub(crate) fn tile_mesh(
        self,
        texture: egui::TextureId,
        rect: egui::Rect,
        shares: (f32, f32, f32, f32),
    ) -> egui::Mesh {
        let mut mesh = egui::Mesh::with_texture(texture);
        for (u, v) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
            let share = (
                shares.0 + u * (shares.2 - shares.0),
                shares.1 + v * (shares.3 - shares.1),
            );
            let (dx, dy) = self.pdf_share_to_display(share);
            mesh.vertices.push(egui::epaint::Vertex {
                pos: rect.min + egui::vec2(dx * rect.width(), dy * rect.height()),
                uv: egui::pos2(u, v),
                color: egui::Color32::WHITE,
            });
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        mesh
    }

    /// Page-space point to screen position, for a page whose displayed rect is `rect` and whose unturned size is `pdf_size`.
    pub(crate) fn pdf_to_screen(
        self,
        point: [f32; 2],
        pdf_size: (f32, f32),
        rect: egui::Rect,
    ) -> egui::Pos2 {
        let (width, height) = self.local_extent(rect);
        let local = (
            point[0] * (width / pdf_size.0),
            point[1] * (height / pdf_size.1),
        );
        let (dx, dy) = self.local_to_display(local, (width, height));
        rect.min + egui::vec2(dx, dy)
    }

    /// Screen position to page-space point, without clamping to the page. Inverse of `pdf_to_screen`.
    pub(crate) fn screen_to_pdf_unclamped(
        self,
        pos: egui::Pos2,
        rect: egui::Rect,
        pdf_size: (f32, f32),
    ) -> [f32; 2] {
        let (width, height) = self.local_extent(rect);
        let (x, y) =
            self.display_to_local((pos.x - rect.min.x, pos.y - rect.min.y), (width, height));
        [
            x / width.max(f32::EPSILON) * pdf_size.0,
            y / height.max(f32::EPSILON) * pdf_size.1,
        ]
    }

    /// Page-space rect `[left, top, right, bottom]` to the screen rect it covers. Opposite corners map to opposite corners
    /// on every quarter turn, so the two mapped corners give the bounds.
    pub(crate) fn pdf_rect_to_screen(
        self,
        [left, top, right, bottom]: [f32; 4],
        pdf_size: (f32, f32),
        rect: egui::Rect,
    ) -> egui::Rect {
        let a = self.pdf_to_screen([left, top], pdf_size, rect);
        let b = self.pdf_to_screen([right, bottom], pdf_size, rect);
        egui::Rect::from_two_pos(a, b)
    }

    /// Mesh that paints a page texture (rendered in page space) into `rect`, turned by this rotation. Valid for every
    /// turn; the view still uses the plain image path at `NONE`.
    pub(crate) fn page_mesh(self, texture: egui::TextureId, rect: egui::Rect) -> egui::Mesh {
        let (width, height) = self.local_extent(rect);
        let mut mesh = egui::Mesh::with_texture(texture);
        // Texture corners in order: top-left, top-right, bottom-right, bottom-left, as (u, v).
        for (u, v) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
            let (dx, dy) = self.local_to_display((u * width, v * height), (width, height));
            mesh.vertices.push(egui::epaint::Vertex {
                pos: rect.min + egui::vec2(dx, dy),
                uv: egui::pos2(u, v),
                color: egui::Color32::WHITE,
            });
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        mesh
    }

    /// Size of the page as if it were unturned, from the displayed rect.
    fn local_extent(self, rect: egui::Rect) -> (f32, f32) {
        if self.swaps_axes() {
            (rect.height(), rect.width())
        } else {
            (rect.width(), rect.height())
        }
    }

    /// Unturned page-local point (from the top-left, `extent` in size) to a point from the top-left of the displayed page.
    fn local_to_display(self, (x, y): (f32, f32), (width, height): (f32, f32)) -> (f32, f32) {
        match self.quarter_turns {
            0 => (x, y),
            1 => (height - y, x),
            2 => (width - x, height - y),
            _ => (y, width - x),
        }
    }

    /// Inverse of `local_to_display`. `extent` is the unturned size.
    fn display_to_local(self, (x, y): (f32, f32), (width, height): (f32, f32)) -> (f32, f32) {
        match self.quarter_turns {
            0 => (x, y),
            1 => (y, height - x),
            2 => (width - x, height - y),
            _ => (width - y, x),
        }
    }
}

/// Page sizes as the layout sees them: each page's size in the orientation it is shown in.
pub(crate) fn effective_page_sizes(
    page_sizes: &[(f32, f32)],
    rotation: ViewRotation,
) -> Vec<(f32, f32)> {
    page_sizes
        .iter()
        .map(|&size| rotation.display_size(size))
        .collect()
}

#[cfg(test)]
mod tests;
