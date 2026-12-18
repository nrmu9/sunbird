//! How a row of Phoenix's member list opens the menu on its person.
//!
//! The row asks the workspace to open it: it leases the workspace and runs a
//! closure there, which takes the request out of the row's frame, boxes the
//! menu's builder around the ids in it, and opens the menu at a point.

use crate::{
   Found,
   index::{
      Index,
      Op,
      Value,
   },
   one,
};

/// The id a member list row gives its menu.
const ROW_MENU: &[u8] = b"member-row-menu-";
/// Where a boxed `FnMut`'s vtable keeps `call_mut`, after its drop, size,
/// alignment and `call_once`.
const CALL_MUT: usize = 0x20;
/// The request out, the workspace's entity, and the flag that it ran.
const OPENER: usize = 0x18;
/// The builder's channel and server, each an `Option` of an id, and its
/// person.
const BUILDER: usize = 0x28;
/// Where the builder keeps the person.
const PERSON: isize = 0x20;
/// Where the request keeps its last pointer.
const LAST: isize = 0x30;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct UserMenu {
   /// `App::update_entity` behind `dyn FnMut(&mut dyn Any, &mut App)`.
   pub update: usize,
   /// The vtable of the closure that opens the menu.
   pub opener: usize,
}

/// Locates [`UserMenu`].
pub fn user_menu(ix: &Index<'_>) -> Found<UserMenu> {
   let row = ix.literal(ROW_MENU).one("the member list row's presses")?;
   let steps = row.steps();
   let mut found = steps
      .iter()
      .enumerate()
      .filter_map(|(at, step)| {
         let Op::Addr { target, .. } = step.op else {
            return None;
         };
         opens(ix, target)?;
         let update = steps[at..].iter().find_map(|step| {
            match step.op {
               Op::Call(callee) => Some(callee),
               _ => None,
            }
         })?;
         Some(UserMenu {
            update,
            opener: target,
         })
      })
      .collect::<Vec<_>>();
   found.dedup();
   one("the closure opening a member's menu", &found)
}

/// Whether `vtable` is of the closure that opens a person's menu: it boxes a
/// builder, whose person it copies by value out of the request's pointers.
fn opens(ix: &Index<'_>, vtable: usize) -> Option<()> {
   let call = boxed(ix, vtable, OPENER)?;
   let call = match ix.func(call).ok()?.steps().first()?.op {
      Op::Jump(to) => to,
      _ => call,
   };
   let open = ix.func(call).ok()?;
   let steps = open.steps();
   let request = steps.iter().any(|step| {
      matches!(step.op, Op::Load {
         offset: LAST,
         size: 8,
         ..
      })
   });
   let person = steps.windows(2).any(|pair| {
      matches!(
         (pair[0].op, pair[1].op),
         (
            Op::Load { reg, offset: 0, size: 8, .. },
            Op::Store { value: Value::Reg(value), offset: PERSON, size: 8, .. },
         ) if reg == value
      )
   });
   (request
      && person
      && open
         .loads()
         .into_iter()
         .any(|target| boxed(ix, target, BUILDER).is_some()))
   .then_some(())
}

/// `call_mut` in the vtable of a closure `size` bytes long.
fn boxed(ix: &Index<'_>, vtable: usize, size: usize) -> Option<usize> {
   let word = |at: usize| ix.image.read_usize(vtable + at);
   (word(8)? == size && word(16)? == 8)
      .then(|| word(CALL_MUT))
      .flatten()
}
