//! Plugin rows in the menu a right click on the picture opens in the media
//! viewer, for `add-image-row`: checkboxes, and Discord's own slider row (the
//! person menu's User Volume) through the item that draws itself.

use std::{
   collections::{
      HashMap,
      VecDeque,
   },
   ffi::c_void,
   mem::MaybeUninit,
   ptr,
   sync::{
      LazyLock,
      Mutex,
      OnceLock,
      PoisonError,
      RwLock,
      mpsc,
   },
   time::Duration,
};

use phoenix_hook::image::Image;
use phoenix_runtime::{
   ImageControl,
   ImageRowEvent,
   UiRefusal,
   WasmImageRow,
};
use phoenix_sigs::{
   layout::MENU_ITEM_SEPARATOR_TAG,
   locate::image_menu::{
      MenuSlider,
      ON_SELECT,
   },
};

use super::{
   MENU_SYMS,
   MenuSymbols,
   RawMenuItem,
   RawMenuVec,
};
use crate::{
   gpui::{
      self,
      RcFnVtbl,
      SharedString,
      hosted::{
         self,
         RawSlider,
      },
   },
   modal::{
      RawEntity,
      follows,
      set_slider,
      slider_value,
   },
   redraw::{
      self,
      Target,
   },
};

/// `(out: *mut Vec<MenuItem>, groups)`, and what its caller left in the other
/// two registers.
type JoinFn = unsafe extern "C" fn(*mut RawMenuVec, usize, usize, usize) -> *mut RawMenuVec;
/// `(out, label, slider)`, taking both by value.
type SliderRowFn = unsafe extern "C" fn(*mut c_void, *mut SharedString, *mut RawSlider);

const MAX_ROWS: usize = 32;
/// How long a slider rests before the plugin hears of it, as Vencord's.
const REST: Duration = Duration::from_millis(100);

static JOIN: OnceLock<JoinFn> = OnceLock::new();
static SLIDER: OnceLock<(MenuSlider, SliderRowFn)> = OnceLock::new();
static ROWS: RwLock<Vec<WasmImageRow>> = RwLock::new(Vec::new());
static TRACKS: LazyLock<Mutex<HashMap<String, Track>>> = LazyLock::new(Mutex::default);

static TOGGLE: RcFnVtbl = vtable(toggled as *const c_void);
static DRAW: RcFnVtbl = vtable(draw as *const c_void);
/// Of a boxed [`Shown`], as a type of no size: Discord would free one that
/// has any with its own allocator after `drop_in_place`.
static TEXT: RcFnVtbl = RcFnVtbl {
   drop_in_place: drop_shown as *const c_void,
   size:          0,
   align:         1,
   call_once:     text as *const c_void,
   call_mut:      text as *const c_void,
   call:          text as *const c_void,
   extra:         ptr::null(),
};

/// How the bubble over a slider's knob writes its value.
struct Shown {
   decimals: u32,
   unit:     String,
}

/// Of a closure that holds a boxed [`WasmImageRow`], the row as the menu
/// opened with it.
const fn vtable(call: *const c_void) -> RcFnVtbl {
   RcFnVtbl {
      drop_in_place: drop_row as *const c_void,
      size: size_of::<usize>(),
      align: align_of::<usize>(),
      call_once: call,
      call_mut: call,
      call,
      extra: ptr::null(),
   }
}

/// A slider's state, which lives on for the next menu: the runtime has no way
/// to drop an entity.
struct Track {
   entity:   RawEntity,
   /// The value last seen in the state.
   seen:     Option<f32>,
   /// What the plugin last asked for, and what it was told since.
   given:    String,
   reported: VecDeque<String>,
   /// The range and decimals the state has.
   range:    Option<(f64, f64, u32)>,
}

/// Values a plugin was told that it has yet to ask for, oldest first.
const MAX_REPORTED: usize = 32;

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let join = match crate::located::IMAGE_MENU.get(ix) {
      Ok(join) => join,
      Err(err) => {
         log::warn!("picture menu: {err}");
         return;
      },
   };
   match crate::located::MENU_SLIDER.get(ix) {
      Ok(found) => {
         // SAFETY: the locator read this constructor off User Volume's row.
         let row = unsafe { std::mem::transmute::<usize, SliderRowFn>(found.row) };
         let _ = SLIDER.set((found, row));
      },
      Err(err) => log::warn!("picture menu: {err}, its sliders are off"),
   }
   // SAFETY: runs from `prepare` before Discord's threads; `joined` forwards
   // the four argument registers and waits for `JOIN`.
   if let Some(orig) = unsafe {
      crate::hook::<JoinFn>(
         image,
         join,
         joined as *const () as usize,
         "picture menu: hook failed",
      )
   } {
      let _ = JOIN.set(orig);
   }
}

pub fn added(row: &WasmImageRow) -> Result<(), UiRefusal> {
   let drawn = match row.control {
      ImageControl::Checkbox(_) => true,
      // The slider divides by its range, in `f32`.
      ImageControl::Slider { min, max, .. }
         if !((single(max) - single(min)).is_normal() && min < max) =>
      {
         return Err(UiRefusal::Failed);
      },
      ImageControl::Slider { .. } => {
         SLIDER.get().is_some() && hosted::has_slider() && crate::modal::has_entities()
      },
   };
   if JOIN.get().is_none() || MENU_SYMS.get().is_none() || !drawn {
      return Err(UiRefusal::NotFoundInThisBuild);
   }
   let mut rows = ROWS.write().unwrap_or_else(PoisonError::into_inner);
   if rows.len() >= MAX_ROWS {
      return Err(UiRefusal::Failed);
   }
   let again = rows.iter().any(|old| old.key == row.key);
   rows.push(row.clone());
   drop(rows);
   if again {
      // The menu stays open when a checkbox is pressed.
      redraw::invalidate_or_fallback(&[Target::Lens]);
   }
   Ok(())
}

pub fn removed(id: u64) {
   ROWS
      .write()
      .unwrap_or_else(PoisonError::into_inner)
      .retain(|row| row.id != id);
}

/// The row that now stands for `key`, the last of those added with it.
fn current(key: &str) -> Option<WasmImageRow> {
   ROWS
      .read()
      .unwrap_or_else(PoisonError::into_inner)
      .iter()
      .rfind(|row| row.key == key)
      .cloned()
}

unsafe extern "C" fn joined(
   out: *mut RawMenuVec,
   groups: usize,
   a2: usize,
   a3: usize,
) -> *mut RawMenuVec {
   // SAFETY: forwards Discord's arguments to the original.
   let ret = unsafe { JOIN.wait()(out, groups, a2, a3) };
   if let Some(syms) = MENU_SYMS.get() {
      // SAFETY: the original just wrote the menu's items to `out`.
      let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
         append(syms, out);
      }));
   }
   ret
}

/// Pushes a separator and the plugins' rows.
///
/// # Safety
///
/// `menu` is the live `Vec<MenuItem>` of a menu being built.
unsafe fn append(syms: &MenuSymbols, menu: *mut RawMenuVec) {
   let mut rows = Vec::<WasmImageRow>::new();
   for row in &*ROWS.read().unwrap_or_else(PoisonError::into_inner) {
      // One added again is there twice until the plugin lets go of the old.
      if let Some(old) = rows.iter_mut().find(|old| old.key == row.key) {
         old.clone_from(row);
      } else {
         rows.push(row.clone());
      }
   }
   let items = rows
      .into_iter()
      .filter_map(|row| item(syms, row))
      .collect::<Vec<_>>();
   if items.is_empty() {
      return;
   }
   let mut separator = RawMenuItem::zeroed();
   separator.put(0, MENU_ITEM_SEPARATOR_TAG);
   for mut item in std::iter::once(separator).chain(items) {
      // SAFETY: the caller's live `Vec`, and `push` moves one item out of
      // `item`, which holds it.
      unsafe { syms.vec_push.push(menu.cast(), item.as_mut_ptr()) };
   }
}

fn item(syms: &MenuSymbols, row: WasmImageRow) -> Option<RawMenuItem> {
   let mut item = RawMenuItem::zeroed();
   let ImageControl::Checkbox(on) = row.control else {
      let (found, _) = SLIDER.get()?;
      item.put(0, found.tag);
      item.put(found.draw, gpui::alloc_rc_box(Box::new(row))?);
      item.put(found.draw + 8, &raw const DRAW);
      return Some(item);
   };
   let label = SharedString::from_str(&row.label);
   let id = gpui::intern_str(&format!("sunbird-image-row-{}", row.key));
   let at = &syms.layout;
   item.put(0, at.action_tag);
   item.put(at.on_click_tag, ON_SELECT);
   item.put(at.on_click, gpui::alloc_rc_box(Box::new(row))?);
   item.put(at.on_click + 8, &raw const TOGGLE);
   let mut named = RawMenuItem::zeroed();
   // SAFETY: `props_new` fills its bytes at `props`, inside the item, its last
   // two arguments whether the row has a checkbox and whether that is on, and
   // `with_id` moves the item into `named`, which fits it.
   unsafe {
      (syms.props_new)(
         item.as_mut_ptr().add(at.props),
         &raw const label,
         1,
         u8::from(on),
      );
      (syms.with_id)(&raw mut named, &raw mut item, id.as_ptr(), id.len());
   }
   Some(named)
}

unsafe extern "C" fn drop_row(data: *mut *mut WasmImageRow) {
   // SAFETY: the last GPUI Rc drops the Box transferred to it in `item`.
   drop(unsafe { Box::from_raw(data.read()) });
}

unsafe extern "C" fn toggled(
   data: *const *const WasmImageRow,
   _window: *mut c_void,
   _app: *mut c_void,
) {
   // SAFETY: the menu's Rc owns this row for the entire callback.
   let row = unsafe { &*data.read() };
   if let ImageControl::Checkbox(on) = row.control {
      report(&row.key, ImageRowEvent::Toggled(!on));
   }
}

/// Answers with the slider's row, on every render of the open menu.
unsafe extern "C" fn draw(
   out: *mut c_void,
   data: *const *const WasmImageRow,
   app: *mut c_void,
) -> *mut c_void {
   // SAFETY: the menu's Rc owns this row for the entire callback.
   let opened = unsafe { &*data.read() };
   // The plugin may have put a checkbox in its place since.
   let row = current(&opened.key)
      .filter(|row| matches!(row.control, ImageControl::Slider { .. }))
      .unwrap_or_else(|| opened.clone());
   // SAFETY: GPUI renders the menu on its main thread with the live `app`.
   let (Some(mut slider), Some((_, build))) = (unsafe { track(&row, app) }, SLIDER.get()) else {
      // `added` took the row only with everything a slider needs, and there
      // is no row to answer with otherwise.
      log::error!("picture menu: a slider row lost its slider");
      std::process::abort();
   };
   let mut label = SharedString::from_str(&row.label);
   // SAFETY: Discord's constructor writes the row it gave room for at `out`,
   // moving the label and the slider out of here.
   unsafe { build(out, &raw mut label, &raw mut slider) };
   out
}

/// The slider of `row`, after taking what the user dragged it to.
///
/// # Safety
///
/// On the GPUI main thread with that frame's live `app`.
unsafe fn track(row: &WasmImageRow, app: *mut c_void) -> Option<RawSlider> {
   let ImageControl::Slider {
      min,
      max,
      value: given,
      decimals,
      ref unit,
   } = row.control
   else {
      return None;
   };
   let mut tracks = TRACKS.lock().unwrap_or_else(PoisonError::into_inner);
   let track = if let Some(track) = tracks.get_mut(&row.key) {
      track
   } else {
      let mut entity = MaybeUninit::<RawEntity>::uninit();
      // SAFETY: the caller's thread and `app`; a true answer wrote the entity.
      let entity = unsafe {
         if !hosted::new_slider_state(entity.as_mut_ptr().cast(), app, single(given)) {
            return None;
         }
         entity.assume_init()
      };
      tracks.entry(row.key.clone()).or_insert(Track {
         entity,
         seen: None,
         given: String::new(),
         reported: VecDeque::new(),
         range: None,
      })
   };
   let Track { entity, seen, .. } = *track;
   let range = Some((min, max, decimals));
   let ranged = track.range.replace((min, max, decimals)) != range;
   let asked = follows(&mut track.given, &mut track.reported, &given.to_string()) || ranged;
   // SAFETY: the caller's live `app`, which the entity came from.
   let held = unsafe { slider_value(app, &entity) }.filter(|_| !asked && seen.is_some());
   if let Some(held) = held {
      if seen.map(f32::to_bits) != Some(held.to_bits()) {
         track.seen = Some(held);
         report(&row.key, ImageRowEvent::Slid(rounded(held, decimals)));
      }
   } else {
      let set = [min, max, 0.1f64.powi(decimals.cast_signed()), given].map(single);
      // SAFETY: as above.
      unsafe { set_slider(app, &entity, set) };
      track.seen = Some(single(given));
   }
   drop(tracks);
   let id = format!("sunbird-image-row-{}", row.key);
   // SAFETY: `entity` is a live `Entity<SliderState>` handle.
   let mut slider = unsafe { hosted::raw_slider(&id, (&raw const entity).cast(), &[]) }?;
   let shown = Box::new(Shown {
      decimals,
      unit: unit.clone(),
   });
   let (found, _) = SLIDER.get()?;
   slider.put(found.text, Box::into_raw(shown));
   slider.put(found.text + 8, &raw const TEXT);
   Some(slider)
}

unsafe extern "C" fn drop_shown(shown: *mut Shown) {
   // SAFETY: the slider drops its formatter once, the Box `track` made.
   drop(unsafe { Box::from_raw(shown) });
}

unsafe extern "C" fn text(
   out: *mut SharedString,
   shown: *const Shown,
   value: f32,
) -> *mut SharedString {
   // SAFETY: the slider owns its formatter while it calls it, with room for
   // the text at `out`.
   unsafe {
      let Shown { decimals, unit } = &*shown;
      let text = format!("{:.*}{unit}", *decimals as usize, rounded(value, *decimals));
      out.write(SharedString::from_str(&text));
   }
   out
}

#[expect(clippy::cast_possible_truncation, reason = "the slider takes f32")]
const fn single(number: f64) -> f32 {
   number as f32
}

fn rounded(value: f32, decimals: u32) -> f64 {
   let scale = 10.0f64.powi(decimals.cast_signed());
   (f64::from(value) * scale).round() / scale
}

/// Passes `event` with the row of `key` to its plugin off Discord's thread, a
/// drag once it rests.
fn report(key: &str, event: ImageRowEvent) {
   static WORKER: OnceLock<Option<mpsc::Sender<(String, ImageRowEvent)>>> = OnceLock::new();
   let worker = WORKER.get_or_init(|| {
      let (sender, events) = mpsc::channel();
      std::thread::Builder::new()
         .name("sunbird-picture-menu".to_owned())
         .spawn(move || pass(&events))
         .inspect_err(|err| log::warn!("picture menu: {err}"))
         .ok()
         .map(|_| sender)
   });
   if let Some(worker) = worker {
      let _ = worker.send((key.to_owned(), event));
   }
}

fn pass(events: &mpsc::Receiver<(String, ImageRowEvent)>) {
   while let Ok(mut last) = events.recv() {
      while let ImageRowEvent::Slid(_) = last.1
         && let Ok(next) = events.recv_timeout(REST)
      {
         if next.0 != last.0 || !matches!(next.1, ImageRowEvent::Slid(_)) {
            tell(&last.0, last.1);
         }
         last = next;
      }
      tell(&last.0, last.1);
   }
}

fn tell(key: &str, event: ImageRowEvent) {
   let Some(row) = current(key) else { return };
   // Its menu may still show the control the plugin has replaced since, or a
   // drag may have rested after its range was.
   let stands = match (&event, &row.control) {
      (
         ImageRowEvent::Slid(value),
         &ImageControl::Slider {
            min, max, decimals, ..
         },
      ) => {
         let end = |end| rounded(single(end), decimals);
         (end(min)..=end(max)).contains(value)
      },
      (ImageRowEvent::Slid(_), _) | (_, ImageControl::Slider { .. }) => false,
      _ => true,
   };
   if !stands {
      return;
   }
   if let ImageRowEvent::Slid(value) = event
      && let Some(track) = TRACKS
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .get_mut(key)
   {
      if track.reported.len() >= MAX_REPORTED {
         track.reported.pop_front();
      }
      track.reported.push_back(value.to_string());
   }
   phoenix_runtime::wasm_image_row(row.id, event);
}
