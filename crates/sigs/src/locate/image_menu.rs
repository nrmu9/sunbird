//! The menu a right click on the picture opens in the media viewer, and the
//! sliders Discord draws in its menus. x86-64 only.

use crate::{
   Found,
   index::{
      Index,
      Op,
      Value,
   },
   locate::{
      hookable,
      menu::MessageMenu,
   },
   only,
};

/// How many calls deep the builder of the rows sits under the menu's own.
const DEPTH: usize = 6;
/// `Fn::call` in an `Rc<dyn Fn>` vtable.
const CALL: usize = 0x28;
/// The kind of click handler that is an `Rc<dyn Fn(&mut Window, &mut App)>`,
/// the only one this menu calls. The message menu's takes the click too.
pub const ON_SELECT: u64 = 1;
/// Past any tag of `MenuItem`.
const TAGS: u64 = 0x10;
/// How far apart the stores filling one item sit.
const NEAR: usize = 8;

/// `fn(out: *mut Vec<MenuItem>, groups)`, which puts the menu's two groups of
/// rows in one list with separators between them. Its rows are the message
/// menu's item type.
///
/// The rows' builder is found by their ids, which the message menu has too,
/// and the join is the one callee up its callers that nothing else calls and
/// that writes a separator.
pub fn image_menu(ix: &Index<'_>, message: &MessageMenu) -> Found<usize> {
   let separator = crate::layout::MENU_ITEM_SEPARATOR_TAG;
   let mut at = ix
      .literal(b"SAVE_IMAGE_MENU_ITEM")
      .and(&ix.literal(b"copy-native-link"))
      .filter(|func| func.start != message.build_fn)
      .one("the picture menu's rows")?
      .start;
   if !ix.func(at)?.calls().contains(&message.with_icon) {
      return Err("the picture menu's rows are not the message menu's".to_owned());
   }
   let makers = ix.func(at)?.calls();
   let mut handlers = makers
      .iter()
      // Most rows are made through a wrapper that only forwards.
      .flat_map(|&maker| {
         ix.func(maker)
            .map_or_else(|_| Vec::new(), |func| func.calls())
      })
      .chain(makers.iter().copied())
      .filter_map(|callee| handler(ix, callee, message))
      .collect::<Vec<_>>();
   handlers.sort_unstable();
   handlers.dedup();
   if handlers != [ON_SELECT] {
      return Err(format!(
         "the picture menu's rows have handlers of kinds {handlers:?}"
      ));
   }
   for _ in 0..DEPTH {
      let mut calls = ix.func(at)?.calls();
      calls.sort_unstable();
      calls.dedup();
      calls.retain(|&callee| {
         hookable(ix, callee).is_ok()
            && ix.func(callee).is_ok_and(|func| {
               func.callers().iter().count() == 1
                  && func.steps().iter().any(|step| {
                     matches!(
                        step.op,
                        Op::Store { value: Value::Imm(tag), size: 8, .. } if tag == separator
                     )
                  })
            })
      });
      if !calls.is_empty() {
         return only(calls, "the picture menu's join");
      }
      at = ix
         .func(at)?
         .callers()
         .one("the picture menu's caller")
         .or_else(|missing| {
            // Linux loads a function it calls in a loop from its slot first.
            let slots = ix.image.pointers_to(at);
            let sites = slots
               .into_iter()
               .flat_map(|slot| ix.loads_of(slot..slot + 1));
            ix.funcs(sites.map(|(site, _)| site).collect::<Vec<_>>())
               .one("the picture menu's caller")
               .map_err(|_| missing)
         })?
         .start;
   }
   Err("the picture menu joins no groups".to_owned())
}

/// The kind of click handler in the action that `constructor` makes.
fn handler(ix: &Index<'_>, constructor: usize, message: &MessageMenu) -> Option<u64> {
   let func = ix.func(constructor).ok()?;
   let at = &message.layout;
   let stored = |wanted: usize| {
      func.steps().iter().find_map(|step| {
         match step.op {
            Op::Store {
               value: Value::Imm(value),
               offset,
               size: 8,
               ..
            } if usize::try_from(offset) == Ok(wanted) => Some(value),
            _ => None,
         }
      })
   };
   (func.calls().contains(&message.props_new) && stored(0) == Some(at.action_tag))
      .then(|| stored(at.on_click_tag))?
}

/// A `MenuItem` that draws itself, as the person menu's User Volume does.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct MenuSlider {
   /// `fn(out, label: *mut SharedString, slider: *mut Slider)`, the row the
   /// closure answers with.
   pub row:  usize,
   /// `MenuItem::Custom`'s tag.
   pub tag:  u64,
   /// Its `Rc<dyn Fn(&mut App) -> row>`.
   pub draw: usize,
   /// The `Slider`'s `Option<Box<dyn Fn(f32) -> SharedString>>`, `None`
   /// from `new`: the text of the bubble over the knob.
   pub text: usize,
}

/// `size` is the `Slider`'s, which the row's constructor boxes.
pub fn menu_slider(ix: &Index<'_>, size: usize) -> Found<MenuSlider> {
   let second = ix.isa.arg(1).ok_or("ISA has no second argument register")?;
   let mut rows = Vec::new();
   let mut draws = Vec::new();
   let mut texts = Vec::new();
   for draw in ix.literal(b"User Volume").iter() {
      // `alloc(align, size)`: the setters around it copy a `Slider` too, with
      // its size in another register.
      let boxes = |callee: &usize| {
         ix.func(*callee).is_ok_and(|func| {
            func.steps().iter().any(|step| {
               matches!(step.op, Op::Imm { reg, value } if reg == second && value == size as u64)
            })
         })
      };
      let made = draw.calls().into_iter().filter(boxes).collect::<Vec<_>>();
      if !made.is_empty() {
         rows.extend(made);
         texts.extend(
            draw
               .calls()
               .into_iter()
               .filter_map(|callee| text(ix, callee, size)),
         );
         draws.extend(draw.callers().iter().map(|caller| caller.start));
      }
   }
   rows.sort_unstable();
   rows.dedup();
   let row = only(rows, "the slider row's constructor")?;
   texts.sort_unstable();
   texts.dedup();
   let text = only(texts, "the slider's formatter")?;
   let mut items = ix
      .all_loads()
      .filter(|&(_, vtable)| {
         vtable % 8 == 0
            && ix
               .image
               .read_usize(vtable + CALL)
               .is_some_and(|call| draws.contains(&call))
      })
      .filter_map(|(site, vtable)| custom(ix, site, vtable))
      .collect::<Vec<_>>();
   items.sort_unstable();
   items.dedup();
   let [(tag, draw)] = items[..] else {
      return Err(format!("User Volume is put in menus as {items:x?}"));
   };
   Ok(MenuSlider {
      row,
      tag,
      draw,
      text,
   })
}

/// Where `setter` puts a formatter that captures nothing in a `Slider` of
/// `size`: the one it boxes is dangling at 1, with its vtable after it.
fn text(ix: &Index<'_>, setter: usize, size: usize) -> Option<usize> {
   let func = ix.func(setter).ok()?;
   let steps = func.steps();
   let stores = |wanted: isize, value: &dyn Fn(Value) -> bool| {
      steps.iter().any(|step| {
         matches!(
            step.op,
            Op::Store { value: stored, offset, size: 8, .. } if offset == wanted && value(stored)
         )
      })
   };
   let vtable = steps.iter().any(|step| {
      matches!(
         step.op,
         Op::Addr { target, .. }
            if ix.image.read_usize(target + 8) == Some(0)
               && ix.image.read_usize(target + 0x10) == Some(1)
      )
   });
   steps
      .iter()
      .find_map(|step| {
         match step.op {
            Op::Store {
               value: Value::Imm(1),
               offset,
               size: 8,
               ..
            } if vtable && stores(offset + 8, &|value| matches!(value, Value::Reg(_))) => {
               usize::try_from(offset).ok()
            },
            _ => None,
         }
      })
      .filter(|at| at + 16 <= size)
}

/// The tag and `Rc` offset of the item the function at `site` puts the
/// closure with `vtable` in.
fn custom(ix: &Index<'_>, site: usize, vtable: usize) -> Option<(u64, usize)> {
   let steps = ix.function(site)?.steps();
   let at = steps.iter().position(|step| step.at == site)?;
   let Op::Addr { reg, target } = steps[at].op else {
      return None;
   };
   if target != vtable {
      return None;
   }
   let (base, offset) = steps[at..].iter().take(NEAR).find_map(|step| {
      match step.op {
         Op::Store {
            value: Value::Reg(value),
            base,
            offset,
            size: 8,
         } if value == reg => Some((base, offset)),
         _ => None,
      }
   })?;
   let tag = steps[at..].iter().take(NEAR).find_map(|step| {
      match step.op {
         Op::Store {
            value: Value::Imm(tag),
            base: into,
            offset: 0,
            size: 8,
         } if into == base && tag < TAGS => Some(tag),
         _ => None,
      }
   })?;
   Some((tag, usize::try_from(offset).ok()?.checked_sub(8)?))
}
