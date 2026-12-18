//! The tooltip `ui.show-tooltip` puts over a composer button for a moment,
//! since Discord's own shows only under the pointer.

use std::{
   sync::{
      Mutex,
      MutexGuard,
      PoisonError,
   },
   time::{
      Duration,
      Instant,
   },
};

use crate::{
   gpui::{
      self,
      RawDiv,
      fraction,
      gpui_rems,
      h_row,
      push_div,
      style_div,
   },
   mana_theme::{
      color_to_hsla,
      read_token,
      sunbird_palette,
   },
};

const POSITION_ABSOLUTE: u8 = 1;
const JUSTIFY_CENTER: u8 = 4;
const WHITE_SPACE_NOWRAP: u8 = 1;
/// How far past the button's sides the box the tooltip is centered in goes.
const REACH_REMS: f32 = -12.0;
/// Between the button and the tooltip.
const GAP_REMS: f32 = 0.5;

struct Tip {
   button: u64,
   text:   String,
   until:  Instant,
}

static TIP: Mutex<Option<Tip>> = Mutex::new(None);

fn tip() -> MutexGuard<'static, Option<Tip>> {
   TIP.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Shows `text` over composer button `button` for `time`, in place of what
/// another call showed.
pub fn show(button: u64, text: &str, time: Duration) {
   let until = Instant::now() + time;
   *tip() = Some(Tip {
      button,
      text: text.to_owned(),
      until,
   });
   super::buttons::invalidate_composers();
   let _ = std::thread::Builder::new()
      .name("sunbird-tooltip".to_owned())
      .spawn(move || {
         std::thread::sleep(time);
         let over = tip().take_if(|tip| tip.until == until).is_some();
         if over {
            super::buttons::invalidate_composers();
         }
      });
}

/// `cell`, the button `button`, with its tooltip above it while it has one.
pub fn over(cell: RawDiv, button: u64) -> RawDiv {
   let text = tip()
      .as_ref()
      .filter(|tip| tip.button == button)
      .map(|tip| tip.text.clone());
   match text.and_then(|text| bubble(&text)) {
      Some(bubble) => push_div(cell, bubble),
      None => cell,
   }
}

fn bubble(text: &str) -> Option<RawDiv> {
   let palette = sunbird_palette();
   let background = read_token("background-surface-highest").unwrap_or(palette.bg_surface);
   let mut label = gpui::text_line(text, color_to_hsla(palette.text, None), 14.0, Some(500.0))?;
   style_div(&mut label, |s| {
      s.solid_background(color_to_hsla(background, None));
      s.lengths(&s.at.corner_radii, gpui_rems(0.5));
      s.lengths(&[s.at.padding[1], s.at.padding[3]], gpui_rems(0.75));
      s.lengths(&[s.at.padding[0], s.at.padding[2]], gpui_rems(0.5));
      s.set(s.at.white_space, WHITE_SPACE_NOWRAP);
   });
   let mut holder = h_row(0.0, false)?;
   style_div(&mut holder, |s| {
      s.set(s.at.position, POSITION_ABSOLUTE);
      s.set(s.at.justify_content, JUSTIFY_CENTER);
      s.lengths(&[s.at.inset[1], s.at.inset[3]], gpui_rems(REACH_REMS));
      s.length(s.at.inset[2], fraction(1.0));
      s.length(s.at.padding[2], gpui_rems(GAP_REMS));
   });
   Some(push_div(holder, label))
}
