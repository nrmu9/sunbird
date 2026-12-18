//! A dialog with a header of the plugin's own in place of the title, laid out
//! as Vencord's server info: the header and its tabs stay put while the body
//! scrolls under them.

use std::cell::RefCell;

use phoenix_runtime::{
   PageKind,
   PageNode,
   SelectEntry,
};

use super::{
   ALIGN_CENTER,
   FLEX_WRAP,
   Listing,
   MODAL_PRESS_VTBL,
   ModalAction,
   OVERFLOW_SCROLL,
   POSITION_ABSOLUTE,
   Tree,
   W_FULL,
   argb_to_hsla,
   div_with_id,
   gpui_px,
   listen_mouse_down,
   panes::DIALOG_CHROME,
   register_modal_action,
   theme_color,
};
use crate::gpui::{
   self,
   RawDiv,
};

/// The top of Discord's dialog, where the header takes the title's place, and
/// the width its close button needs there.
const TITLE: f32 = 72.0;
const CLOSE: f32 = 56.0;
/// Discord's padding beside a dialog's body, which the sheet has its own of.
const BODY_SIDES: f32 = 24.0;
/// Around the header's icon and name.
const HEADER: f32 = 8.0;
/// Beside the tabs and above and below their labels, and between tabs.
const TABS: f32 = 12.0;
const TAB_GAP: f32 = 40.0;
/// What the tabs take of the body's height.
const BAR: f32 = 28.0;
/// Around the body, and beside a banner.
const CONTENT: f32 = 16.0;
const BANNER: f32 = 8.0;

const OVERFLOW_HIDDEN: u8 = 2;

const TOP: usize = 0;
const RIGHT: usize = 1;
const BOTTOM: usize = 2;
const LEFT: usize = 3;

thread_local! {
   /// The header as this frame's tree drew it, which goes over the dialog's
   /// title, out of the body that would cut it off.
   static HEADER_DRAWN: RefCell<Option<RawDiv>> = const { RefCell::new(None) };
}

/// Forgets a header an earlier frame drew for nothing.
pub(super) fn start_frame() {
   HEADER_DRAWN.set(None);
}

/// The header, once the dialog's body was drawn.
pub(super) fn take_header() -> Option<RawDiv> {
   HEADER_DRAWN.take()
}

/// `text` as Vencord's `Heading`: 16px in medium weight.
pub(super) fn heading(text: &str, argb: Option<u32>) -> Option<RawDiv> {
   let color = argb.map_or_else(|| theme_color("text-default", 1.0), argb_to_hsla);
   gpui::text_line(text, color, 16.0, Some(500.0))
}

impl Tree<'_> {
   /// `header` over `root`'s children, which scroll once the window has no
   /// room for them.
   pub(super) fn sheet(&self, header: &PageNode, root: &PageNode) -> Option<RawDiv> {
      let tree = Tree {
         listing: Listing::Sheet,
         ..*self
      };
      let mut sheet = gpui::v_stack(0.0)?;
      gpui::style_div(&mut sheet, |s| {
         s.lengths(
            &[s.at.margin[LEFT], s.at.margin[RIGHT]],
            gpui_px(-BODY_SIDES),
         );
      });
      let mut top = gpui::v_stack(0.0)?;
      let parts = match header.children.as_slice() {
         [] => std::slice::from_ref(header),
         parts => parts,
      };
      for part in parts {
         let drawn = tree.build(part)?;
         if matches!(part.kind, PageKind::Tabs { .. }) {
            sheet = gpui::push_div(sheet, drawn);
         } else {
            top = gpui::push_div(top, drawn);
         }
      }
      gpui::style_div(&mut top, |s| {
         s.set(s.at.position, POSITION_ABSOLUTE);
         s.lengths(&[s.at.inset[TOP], s.at.inset[LEFT]], gpui_px(0.0));
         s.length(s.at.inset[RIGHT], gpui_px(CLOSE));
         s.length(s.at.size[1], gpui_px(TITLE));
         s.set(s.at.justify_content, ALIGN_CENTER);
         s.lengths(&s.at.padding, gpui_px(HEADER));
      });
      HEADER_DRAWN.set(Some(top));
      let space = crate::floating_panels::window_height().map_or(f32::MAX, |window| {
         (window - DIALOG_CHROME - BAR).max(CONTENT)
      });
      // Other content starts at its top, as it has its own first child.
      let id = format!("{}-{}", self.id(root), root.children.first()?.key);
      let mut inner = gpui::v_stack(0.0)?;
      gpui::style_div(&mut inner, |s| {
         s.length(s.at.size[0], W_FULL);
         s.length(s.at.max_size[1], gpui_px(space));
         s.set(s.at.overflow_y, OVERFLOW_SCROLL);
      });
      let mut inner = div_with_id(self.msym, inner, &id);
      for child in &root.children {
         let side = match &child.children[..] {
            _ if matches!(child.kind, PageKind::Banner { .. }) => BANNER,
            [only] if matches!(only.kind, PageKind::Banner { .. }) => BANNER,
            _ => CONTENT,
         };
         let Some(drawn) = tree.build(child) else {
            continue;
         };
         let mut part = gpui::raw_div()?;
         gpui::style_div(&mut part, |s| {
            s.length(s.at.size[0], W_FULL);
            s.float(s.at.flex_shrink, 0.0);
            s.lengths(&[s.at.padding[LEFT], s.at.padding[RIGHT]], gpui_px(side));
            if side == CONTENT {
               s.lengths(&[s.at.padding[TOP], s.at.padding[BOTTOM]], gpui_px(CONTENT));
            }
         });
         inner = gpui::push_div(inner, gpui::push_div(part, drawn));
      }
      let body = tree.beside_bar(inner, &id, &root.children, space)?;
      Some(gpui::push_div(sheet, body))
   }

   /// `tabs` as the bar under the header: gray, the picked one underlined and
   /// any other under the pointer.
   pub(super) fn sheet_tabs(
      &self,
      node: &PageNode,
      entries: &[SelectEntry],
      selected: Option<&str>,
   ) -> Option<RawDiv> {
      let color = theme_color("interactive-icon-default", 0.7);
      let lit = theme_color("interactive-icon-active", 1.0);
      let mut bar = gpui::h_row(TAB_GAP, false)?;
      gpui::style_div(&mut bar, |s| {
         s.set(s.at.flex_wrap, FLEX_WRAP);
         s.lengths(&[s.at.margin[LEFT], s.at.margin[RIGHT]], gpui_px(TABS));
         s.length(s.at.margin[TOP], gpui_px(-TABS));
         s.length(s.at.border_widths[BOTTOM], gpui_px(1.0));
         s.hsla(s.at.border_color, theme_color("border-subtle", 0.12));
      });
      for (at, (entry, press)) in entries.iter().zip(self.picks(node, entries)).enumerate() {
         let picked = selected == Some(entry.value.as_str());
         let mut tab = gpui::raw_div()?;
         gpui::style_div(&mut tab, |s| {
            s.lengths(&[s.at.padding[TOP], s.at.padding[BOTTOM]], gpui_px(TABS));
            s.length(s.at.border_widths[BOTTOM], gpui_px(2.0));
            s.hsla(s.at.border_color, if picked { lit } else { [0.0; 4] });
         });
         #[cfg(x86_desktop)]
         if !picked && gpui::supports_hover_style() {
            gpui::hover_style(&mut tab, &format!("{}-{at}", self.id(node)), |s| {
               s.hsla(s.at.border_color, lit);
            });
         }
         #[cfg(not(x86_desktop))]
         let _ = at;
         let mut line = gpui::text_line(&entry.label, color, 16.0, Some(500.0))?;
         gpui::style_div(&mut line, |s| s.length(s.at.line_height, gpui_px(14.0)));
         tab = gpui::push_div(tab, line);
         if !picked {
            let action = register_modal_action(ModalAction::PageButton(press));
            gpui::pointing(&mut tab);
            listen_mouse_down(&mut tab, (action + 1) as *mut u8, &MODAL_PRESS_VTBL);
         }
         bar = gpui::push_div(bar, tab);
      }
      Some(bar)
   }

   /// `url` across its space, cropped to `height`.
   pub(super) fn banner(url: &str, height: u32) -> Option<RawDiv> {
      let height = f32::from(u16::try_from(height).unwrap_or(u16::MAX));
      let mut image = gpui::banner_any(url, height)?;
      let mut wrap = gpui::raw_div()?;
      gpui::style_div(&mut wrap, |s| {
         s.length(s.at.size[0], W_FULL);
         s.length(s.at.size[1], gpui_px(height));
         // A picture fitted to cover its box is drawn past it.
         s.set(s.at.overflow_x, OVERFLOW_HIDDEN);
         s.set(s.at.overflow_y, OVERFLOW_HIDDEN);
      });
      gpui::push_any(&mut wrap, &mut image).then_some(wrap)
   }

   /// A picture as it is, with only avatars round.
   pub(super) fn sheet_image(url: &str, width: u32, height: u32) -> Option<RawDiv> {
      let px = |len: u32| f32::from(u16::try_from(len).unwrap_or(u16::MAX));
      let radius = if url.contains("avatars/") {
         px(width) * 0.5
      } else {
         0.0
      };
      let mut image = gpui::image_any(url, px(width), px(height), radius)?;
      let mut wrap = gpui::raw_div()?;
      gpui::push_any(&mut wrap, &mut image).then_some(wrap)
   }
}
