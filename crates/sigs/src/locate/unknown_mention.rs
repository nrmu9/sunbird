//! How Phoenix writes a mention of a user it has not loaded.
//!
//! The rich text renderer asks one function for the placeholder of a mention
//! that names nothing, by what it would have named, then pushes that text as a
//! link carrying the mention's id.

use std::{
   collections::{
      BTreeMap,
      HashMap,
   },
   ops::Range,
};

use crate::{
   Found,
   index::{
      Func,
      Index,
      Isa,
      Op,
      Value,
      flow::{
         self,
         Val,
      },
      op,
   },
   locate::{
      gpui,
      hookable,
   },
};

/// The key of Discord's text for an unloaded user's mention.
const USER: &[u8] = b"UNKNOWN_USER_MENTION_PLACEHOLDER";

/// Where Windows passes a fifth integer argument, above the shadow space.
const WIN64_FIFTH: isize = 0x20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct UnknownMention {
   /// `fn(kind: u8) -> String`, the string returned through a slot.
   pub placeholder: usize,
   /// The `kind` of a user's placeholder.
   pub kind:        u8,
   /// `fn(&mut builder, text: *const u8, len: usize, &style, &link)`, which
   /// copies the text.
   pub push:        usize,
   /// The user's id in the `link` pushed after a user's placeholder.
   pub user:        usize,
}

/// GPUI's `StyledText`, which every mention is drawn with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StyledText {
   /// `request_layout(&mut text, id, inspector id, window, app) -> LayoutId`.
   pub lay_out: usize,
   pub size:    usize,
}

/// Locates [`UnknownMention`].
///
/// The placeholder is the one caller of the key's loader that another caller
/// of it, the renderer, also calls. The renderer asks for a user's, then pushes
/// it with the link it just built, whose id it stores from a register. Every
/// other placeholder it asks for goes out as plain text.
pub fn unknown_mention(ix: &Index<'_>) -> Found<UnknownMention> {
   if !matches!(ix.isa, Isa::X86_64 { .. }) {
      return Err("unloaded users' mentions are read off x86-64 code only".into());
   }
   let askers = ix.literal(USER).callers();
   let mut found = askers
      .iter()
      .flat_map(|renderer| {
         askers
            .iter()
            .filter(|asked| asked.start != renderer.start)
            .filter_map(|asked| pushed(ix, renderer, asked.start))
            .collect::<Vec<_>>()
      })
      .collect::<Vec<_>>();
   found.dedup();
   let found = crate::one("an unloaded user's mention", &found)?;
   hookable(ix, found.placeholder)?;
   hookable(ix, found.push)?;
   Ok(found)
}

/// The placeholder `renderer` asks `placeholder` for and pushes as a link.
fn pushed(ix: &Index<'_>, renderer: &Func<'_>, placeholder: usize) -> Option<UnknownMention> {
   let kind_arg = usize::from(ix.isa.slot_arg(0)?);
   let steps = renderer.steps();
   let mut sites = HashMap::<usize, usize>::new();
   for step in &steps {
      if let Op::Call(to) = step.op {
         *sites.entry(to).or_default() += 1;
      }
   }
   let mut asked = None;
   // What the stack holds since the ask: where each register or number went.
   let mut stored = HashMap::<isize, Value>::new();
   let mut found = None;
   flow::walk(ix.isa, &steps, |_, step, regs| {
      if found.is_some() {
         return;
      }
      match step.op {
         Op::Call(to) if to == placeholder => {
            asked = match regs[kind_arg] {
               Val::Imm(kind) => u8::try_from(kind).ok(),
               _ => None,
            };
            stored.clear();
         },
         // Links are pushed for every kind of mention and URL, so the push is
         // called from all over the renderer, unlike the drops on the way.
         Op::Call(to)
            if let Some(kind) = asked
               && sites[&to] >= 5 =>
         {
            let passed = ix.isa.arg(4).or_else(|| {
               let Val::Stack(sp) = regs[usize::from(ix.isa.sp())] else {
                  return None;
               };
               match stored.get(&(sp + WIN64_FIFTH)) {
                  Some(Value::Reg(reg)) => Some(*reg),
                  _ => None,
               }
            });
            if let Some(Val::Stack(link)) = passed.map(|reg| regs[usize::from(reg)])
               && let Some(user) = (8..0x40)
                  .step_by(8)
                  .find(|at| matches!(stored.get(&(link + at)), Some(Value::Reg(_))))
               && matches!(stored.get(&link), Some(Value::Imm(_)))
            {
               found = Some(UnknownMention {
                  placeholder,
                  kind,
                  push: to,
                  user: user.unsigned_abs(),
               });
            }
         },
         Op::Store {
            value,
            base,
            offset,
            size: 8,
         } => {
            if let Val::Stack(at) = regs[usize::from(base)] {
               stored.insert(at + offset, value);
            }
         },
         Op::Jump(_) | Op::Ret => asked = None,
         _ => {},
      }
   });
   found
}

/// GPUI's `ElementObject` vtable: drop, size and align, then
/// `inner_element` and `request_layout` ahead of three more methods.
const INNER: usize = 3 * 8;
const REQUEST_LAYOUT: usize = 4 * 8;
const METHODS: Range<usize> = 3..8;

/// More callers than the text layout and the elements that use it have.
const CALLERS: usize = 8;

/// Locates [`StyledText`].
///
/// A `SharedString` drawn by itself and a `StyledText` lay out through the
/// same function, two calls below their `request_layout`s. Of the other
/// elements that reach it there, a `&str` is smaller than a `SharedString` and
/// the rest hold a `StyledText` and more.
pub fn styled_text(ix: &Index<'_>) -> Found<StyledText> {
   if !matches!(ix.isa, Isa::X86_64 { .. }) {
      return Err("styled texts are read off x86-64 code only".into());
   }
   let str_into_any = gpui::gpui(ix)?.str_into_any.ok_or("no str_into_any")?;
   let mut elements = BTreeMap::new();
   let mut targets = ix.all_loads().map(|(_, to)| to).collect::<Vec<_>>();
   targets.sort_unstable();
   targets.dedup();
   for vtable in targets {
      if let Some(laid_out) = laid_out(ix, vtable) {
         elements
            .entry(laid_out)
            .or_insert_with(Vec::new)
            .push(vtable);
      }
   }
   let string = ix
      .func(str_into_any)?
      .loads()
      .into_iter()
      .find_map(|vtable| Some((laid_out(ix, vtable)?, element(ix, vtable)?)));
   let (string_layout, string) = string.ok_or("str_into_any makes no element")?;

   let mut texts = ix
      .func(string_layout)?
      .calls()
      .into_iter()
      .filter_map(|callee| ix.func(callee).ok())
      .flat_map(|callee| callee.calls())
      .filter(|&shared| ix.call_sites(shared).len() <= CALLERS)
      .filter_map(|shared| ix.func(shared).ok())
      .flat_map(|shared| shared.callers().into_iter())
      .flat_map(|lay_out| {
         lay_out
            .callers()
            .iter()
            .filter_map(|func| elements.get(&func.start))
            .flatten()
            .filter_map(|&vtable| element(ix, vtable))
            .filter(|found| found.at == 0 && found.size > string.size)
            .map(|found| {
               StyledText {
                  lay_out: lay_out.start,
                  size:    found.size,
               }
            })
            .collect::<Vec<_>>()
      })
      .collect::<Vec<_>>();
   let size = texts.iter().map(|text| text.size).min();
   texts.retain(|text| Some(text.size) == size);
   texts.dedup();
   let found = crate::one("StyledText's layout", &texts)?;
   hookable(ix, found.lay_out)?;
   Ok(found)
}

#[derive(Debug, PartialEq, Eq)]
struct Element {
   vtable: usize,
   at:     usize,
   size:   usize,
}

/// The function `vtable`'s `request_layout` jumps to, if it is an element's
/// vtable.
fn laid_out(ix: &Index<'_>, vtable: usize) -> Option<usize> {
   let word = |at: usize| ix.image.read_usize(vtable + at);
   if word(16) != Some(8)
      || !METHODS
         .into_iter()
         .all(|slot| word(slot * 8).is_some_and(|at| ix.image.is_code(at)))
   {
      return None;
   }
   let method = word(REQUEST_LAYOUT)?;
   let code = op::decode_head(ix.image, ix.isa, method, method + 16, 1);
   match code.first()?.op {
      Op::Jump(to) => Some(to),
      _ => Some(method),
   }
}

/// The element of `vtable` as its `inner_element` gives it: `&mut self.element
/// as &mut dyn Any`.
fn element(ix: &Index<'_>, vtable: usize) -> Option<Element> {
   let method = ix.image.read_usize(vtable + INNER)?;
   let this = ix.isa.arg(0)?;
   let (mut at, mut any) = (None, None);
   for step in op::decode_head(ix.image, ix.isa, method, method + 32, 3) {
      match step.op {
         Op::Move { src, .. } if src == this => at = Some(0),
         Op::Offset { base, offset, .. } if base == this => at = usize::try_from(offset).ok(),
         Op::Addr { target, .. } => any = Some(target),
         _ => {},
      }
   }
   Some(Element {
      vtable,
      at: at?,
      size: ix.image.read_usize(any? + 8)?,
   })
}
