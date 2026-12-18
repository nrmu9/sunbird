//! Message text mixed with its author's role color, the way CSS's
//! `color-mix(in oklab, ..)` does.

use std::sync::atomic::{
   AtomicU8,
   Ordering,
};

/// How much of the role color goes into the text, in percent. 0 leaves it.
static SHARE: AtomicU8 = AtomicU8::new(0);

/// Mixes `percent` of the author's color into message text, 0 for none.
pub fn mix(percent: u8) {
   if SHARE.swap(percent, Ordering::AcqRel) != percent {
      crate::accessories::invalidate_discord_windows();
   }
}

/// Whether this build's members' colors and message text can both be reached.
pub fn ready() -> bool {
   super::MEMBER.get().is_some() && crate::accessories::tints_body()
}

pub fn active() -> bool {
   SHARE.load(Ordering::Acquire) != 0
}

/// The color of `message`'s text, which Discord draws in `own`, both
/// `0xRRGGBBAA`. `None` when its author has no role color.
pub fn body_color(message: u64, own: u32) -> Option<u32> {
   let share = SHARE.load(Ordering::Acquire);
   if share == 0 {
      return None;
   }
   let row = super::row(message)?;
   let color = super::member_color(row.guild?, row.author?)?;
   Some(oklab_mix(own, color, f32::from(share) / 100.0))
}

/// `share` of `color` (`0xRRGGBB`) in `own` (`0xRRGGBBAA`), keeping `own`'s
/// alpha.
fn oklab_mix(own: u32, color: u32, share: f32) -> u32 {
   let [from, to] = [own >> 8, color].map(to_oklab);
   let [l, a, b] = std::array::from_fn(|i| (to[i] - from[i]).mul_add(share, from[i]));
   from_oklab([l, a, b]) << 8 | (own & 0xFF)
}

/// <https://bottosson.github.io/posts/oklab/>.
fn to_oklab(rgb: u32) -> [f32; 3] {
   let [_, r, g, b] = rgb.to_be_bytes().map(|channel| {
      let value = f32::from(channel) / 255.0;
      if value <= 0.04045 {
         value / 12.92
      } else {
         ((value + 0.055) / 1.055).powf(2.4)
      }
   });
   let cone = |by: [f32; 3]| dot(by, [r, g, b]).cbrt();
   let lms = [
      cone([0.412_221_46, 0.536_332_55, 0.051_445_995]),
      cone([0.211_903_5, 0.680_699_5, 0.107_396_96]),
      cone([0.088_302_46, 0.281_718_85, 0.629_978_7]),
   ];
   [
      dot([0.210_454_26, 0.793_617_8, -0.004_072_047], lms),
      dot([1.977_998_5, -2.428_592_2, 0.450_593_7], lms),
      dot([0.025_904_037, 0.782_771_77, -0.808_675_77], lms),
   ]
}

fn from_oklab(lab: [f32; 3]) -> u32 {
   let cone = |by: [f32; 3]| dot(by, lab).powi(3);
   let lms = [
      cone([1.0, 0.396_337_78, 0.215_803_76]),
      cone([1.0, -0.105_561_346, -0.063_854_17]),
      cone([1.0, -0.089_484_18, -1.291_485_5]),
   ];
   let channel = |by: [f32; 3]| {
      let value = dot(by, lms);
      let value = if value <= 0.003_130_8 {
         value * 12.92
      } else {
         1.055_f32.mul_add(value.powf(1.0 / 2.4), -0.055)
      };
      #[expect(
         clippy::cast_possible_truncation,
         clippy::cast_sign_loss,
         reason = "clamped to a byte"
      )]
      let byte = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
      byte
   };
   u32::from_be_bytes([
      0,
      channel([4.076_741_7, -3.307_711_6, 0.230_969_94]),
      channel([-1.268_438, 2.609_757_4, -0.341_319_38]),
      channel([-0.004_196_086_3, -0.703_418_6, 1.707_614_7]),
   ])
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
   a[2].mul_add(b[2], a[0].mul_add(b[0], a[1] * b[1]))
}

#[cfg(test)]
mod tests {
   use super::oklab_mix;

   /// Against Chromium's `color-mix(in oklab, ..)`.
   #[test]
   fn mixes_as_css_does() {
      assert_eq!(oklab_mix(0x1234_5678, 0x0012_3456, 0.3), 0x1234_5678);
      assert_eq!(oklab_mix(0xDBDE_E1FF, 0x0057_F287, 1.0), 0x57F2_87FF);
      assert_eq!(oklab_mix(0xFFFF_FFFF, 0, 0.5), 0x6363_63FF);
   }
}
