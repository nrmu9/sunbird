//! A member's role color, and the places that draw a name without one.
//!
//! Those are mentions, the member list's role headers, people in voice under
//! their channel, and the dialogs of who reacted and who voted.

use iced_x86::{
   Decoder,
   DecoderOptions,
   Mnemonic,
   OpKind,
};

use crate::{
   Found,
   index::{
      Func,
      Index,
      Native,
      Op,
      Reg,
      Step,
      Value,
      flow::{
         self,
         Val,
      },
      op,
   },
   locate::{
      ARG,
      Frame,
      arg_offset,
      framed_steps,
      regs_of,
      rep_movsb,
      rows::{
         SAVED,
         x86_frame,
      },
      seeded_steps,
      selectable::holders,
      stack_arg,
      stack_arity,
   },
   only,
};

/// The most the getter around the role lookup spans: one call and a field.
const GETTER_SIZE: usize = 0x40;
/// The most a caller that only reads one color under the store's lock spans.
const READER_SIZE: usize = 0x140;
/// The most the lookup of a view's client spans, a wrapper that takes the
/// view's context apart.
const CLIENT_SIZE: usize = 0x20;
/// The most a wrapper that panics without a client spans.
const EXPECT_SIZE: usize = 0x80;
/// The most the search for the run at a position spans.
const STYLE_AT_SIZE: usize = 0x100;
/// How many steps before a link's push the builder stores its kind and id.
const PUSH_REACH: usize = 70;

/// Asking Discord's store for a member's role color, as its message headers do.
#[derive(
   Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub struct MemberColor {
   /// `fn(&Store, guild: u64, user: u64) -> Option<u32>`, `0xRRGGBB` of the
   /// highest role with a color.
   pub color:   usize,
   /// `fn(&Context) -> Option<&Client>`, where a context is the `&App` and
   /// the view's entity id. Null for a view inside the one that has it.
   pub client:  usize,
   /// Where a client keeps what `read` borrows the store from.
   pub handle:  isize,
   /// `fn(&mut Guard, &Handle, &Location)`, recursive, so a detour under
   /// another read of the store may call it.
   pub read:    usize,
   /// `fn(&mut Guard)`.
   pub release: usize,
   /// Where the lock a guard points at keeps the store.
   pub store:   isize,
}

/// The run style markup is drawn with, and the links that cover its text.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct MentionStyle {
   /// `fn(out: &mut Style, &Markup, at: usize) -> &mut Style`.
   pub style_at: usize,
   /// Where a style keeps its mention tag: -1 for none, 2 for a plain one,
   /// and 0 for one in a role's color.
   pub tag:      isize,
   /// Where a style keeps that color, `0xRRGGBB`.
   pub color:    isize,
   /// Where markup keeps its links' pointer, with their count 8 bytes on.
   pub links:    isize,
   /// The size of a link, which opens with the range of text it covers.
   pub stride:   usize,
   /// Where a link keeps its kind, with a user's id 8 bytes on.
   pub kind:     isize,
   /// The kind of a user mention.
   pub user:     u64,
}

/// [`MemberColor`], from the message header's own lookup.
pub fn member_color(ix: &Index<'_>) -> Found<MemberColor> {
   let header = ix.source("chat/message/header.rs");
   let getters = header
      .iter()
      .flat_map(Func::calls)
      .filter(|&at| ix.func(at).is_ok_and(|func| gets_color(ix, &func)))
      .collect::<Vec<_>>();
   let color = only(getters, "the member color getter")?;
   let client = client_of(ix, color)?;
   let readers = ix
      .func(color)?
      .callers()
      .iter()
      .filter(|func| func.size() <= READER_SIZE)
      .filter_map(|func| reader(ix, func, color, client))
      .collect::<Vec<_>>();
   only(readers, "the member color's store guard")
}

/// The client lookup that Discord's own readers of `color` open with.
fn client_of(ix: &Index<'_>, color: usize) -> Found<usize> {
   let mut wrappers = ix
      .func(color)?
      .callers()
      .iter()
      .flat_map(Func::calls)
      .collect::<Vec<_>>();
   wrappers.sort_unstable();
   wrappers.dedup();
   let found = wrappers
      .into_iter()
      .filter_map(|at| ix.func(at).ok())
      .filter(|func| func.size() <= EXPECT_SIZE)
      .filter_map(|func| func.call(0).ok())
      .filter(|func| takes_context(ix, func))
      .map(|func| func.start)
      .collect();
   only(found, "a view's client")
}

/// Whether `func` only hands the app and both halves of the entity id of its
/// context on.
fn takes_context(ix: &Index<'_>, func: &Func<'_>) -> bool {
   let Some(context) = ix.isa.arg(0) else {
      return false;
   };
   if func.size() > CLIENT_SIZE {
      return false;
   }
   let steps = func.steps();
   let loads = |at: isize, wide: u8| {
      steps.iter().any(|step| {
         matches!(step.op, Op::Load { base, offset, size, .. } if base == context && offset == at && size == wide)
      })
   };
   loads(0, 8)
      && loads(8, 4)
      && loads(12, 4)
      && matches!(
         steps.last(),
         Some(Step {
            op: Op::Jump(_),
            ..
         })
      )
}

/// Whether `func` calls the role lookup and returns a `u32` of what it found.
fn gets_color(ix: &Index<'_>, func: &Func<'_>) -> bool {
   if func.size() > GETTER_SIZE {
      return false;
   }
   let steps = func.steps();
   let calls = steps.iter().filter(|step| flow::calls(step)).count();
   calls == 1
      && steps
         .iter()
         .skip_while(|step| !flow::calls(step))
         .any(|step| matches!(step.op, Op::Load { base, size: 4, .. } if base == ix.isa.ret()))
}

/// A caller that takes the handle from its client, borrows the store, asks for
/// `color` and drops the borrow, in four calls.
fn reader(ix: &Index<'_>, func: &Func<'_>, color: usize, client: usize) -> Option<MemberColor> {
   let this = ix.isa.arg(0)?;
   let steps = func.steps();
   let calls = steps
      .iter()
      .enumerate()
      .filter_map(|(i, step)| Some((i, func.callee(step)?)))
      .collect::<Vec<_>>();
   let at = calls.iter().position(|&(_, to)| to == color)?;
   let [(_, handle), (read_at, read), (color_at, _), (_, release)] =
      *calls.get(at.checked_sub(2)?..at + 2)?
   else {
      return None;
   };
   let handle = op::decode_head(ix.image, ix.isa, handle, handle + 0x10, 2);
   let &[
      Step {
         op: Op::Offset { reg, base, offset },
         ..
      },
      Step { op: Op::Ret, .. },
   ] = handle.as_slice()
   else {
      return None;
   };
   if reg != ix.isa.ret() || base != this {
      return None;
   }
   let store = steps[read_at + 1..color_at].iter().find_map(|step| {
      match step.op {
         Op::Offset { reg, base, offset } if reg == this && base == this => Some(offset),
         _ => None,
      }
   })?;
   Some(MemberColor {
      color,
      client,
      handle: offset,
      read,
      release,
      store,
   })
}

/// [`MentionStyle`], from the two painters of chat text and the builder of
/// the markup they paint.
pub fn mention_style(ix: &Index<'_>) -> Found<MentionStyle> {
   let shapers = callees(
      ix,
      &ix.source("markup/src/chat/tree.rs")
         .iter()
         .copied()
         .collect::<Vec<_>>(),
   );
   let painters = callees(
      ix,
      &ix.source("chat-timeline-view/src/text.rs")
         .iter()
         .copied()
         .collect::<Vec<_>>(),
   );
   let style_at = only(
      shared(&shapers, &painters)
         .filter(|func| finds_run(ix, func))
         .map(|func| func.start)
         .collect::<Vec<_>>(),
      "the style of a text position",
   )?;
   let (tag, color) = only(
      shared(&callees(ix, &shapers), &callees(ix, &painters))
         .filter_map(|func| role_fields(ix, func))
         .collect::<Vec<_>>(),
      "a mention's role color",
   )?;
   let builder = ix
      .literal(b"unknown-game")
      .and(&ix.literal(b"@everyone"))
      .one("the markup builder")?;
   let (push, user) = user_link(&builder, tag)?;
   let (links, stride, kind) =
      link_list(ix, &ix.func(push)?).ok_or("the link push does not append a range and its link")?;
   Ok(MentionStyle {
      style_at,
      tag,
      color,
      links,
      stride,
      kind,
      user,
   })
}

/// Every function `funcs` call, each once.
fn callees<'ix>(ix: &'ix Index<'ix>, funcs: &[Func<'ix>]) -> Vec<Func<'ix>> {
   let mut starts = funcs.iter().flat_map(Func::calls).collect::<Vec<_>>();
   starts.sort_unstable();
   starts.dedup();
   starts
      .into_iter()
      .filter_map(|start| ix.func(start).ok())
      .collect()
}

fn shared<'a, 'ix>(
   a: &'a [Func<'ix>],
   b: &'a [Func<'ix>],
) -> impl Iterator<Item = &'a Func<'ix>> + 'a {
   a.iter()
      .filter(|func| b.iter().any(|other| other.start == func.start))
}

/// Whether `func` copies out the style of the run its position falls in: a
/// short loop over the runs of its second argument that ends in one block copy.
/// Linux makes the style of a position past them in a call.
fn finds_run(ix: &Index<'_>, func: &Func<'_>) -> bool {
   let Some(markup) = ix.isa.arg(1) else {
      return false;
   };
   let steps = func.steps();
   func.size() <= STYLE_AT_SIZE
      && func.calls().len() <= 1
      && steps
         .iter()
         .any(|step| matches!(step.op, Op::Load { base, size: 8, .. } if base == markup))
      && steps.iter().any(|step| rep_movsb(ix, step))
}

/// `(tag, color)` when `func` picks a run's text color: it tests a tag of its
/// style against -1, and hands the color kept with it to the palette.
fn role_fields(ix: &Index<'_>, func: &Func<'_>) -> Option<(isize, isize)> {
   let color_arg = ix.isa.arg(3)?;
   let steps = func.steps();
   let (at, style, tag) = steps.windows(2).enumerate().find_map(|(i, pair)| {
      match (pair[0].op, pair[1].op) {
         (
            Op::Load {
               reg,
               base,
               offset,
               size: 4,
            },
            Op::Cmp { reg: tested, value },
         ) if reg == tested && value & 0xFFFF_FFFF == 0xFFFF_FFFF => Some((i, base, offset)),
         _ => None,
      }
   })?;
   let color = steps[at..]
      .iter()
      .take_while(|step| !flow::calls(step))
      .find_map(|step| {
         match step.op {
            Op::Load {
               reg,
               base,
               offset,
               size: 4,
            } if reg == color_arg && base == style => Some(offset),
            _ => None,
         }
      })?;
   Some((tag, color))
}

/// `(push, kind)` of the builder's user mentions: the plain mentions whose
/// link is a kind followed by an id from a register. A role's link keeps a
/// constant between the two.
fn user_link(builder: &Func<'_>, tag: isize) -> Found<(usize, u64)> {
   let steps = builder.steps();
   let mut found = Vec::new();
   for (at, step) in steps.iter().enumerate() {
      if !matches!(step.op, Op::Store { value: Value::Imm(2), offset, size: 4, .. } if offset == tag)
      {
         continue;
      }
      let Some(call) = (at..steps.len().min(at + PUSH_REACH)).find(|&i| flow::calls(&steps[i]))
      else {
         continue;
      };
      let Some(push) = builder.callee(&steps[call]) else {
         continue;
      };
      let kind = steps[at..call].iter().rev().find_map(|step| {
         match step.op {
            Op::Store {
               value: Value::Imm(kind),
               base,
               offset,
               size: 8,
            } => Some((kind, base, offset)),
            _ => None,
         }
      });
      let Some((kind, base, slot)) = kind else {
         continue;
      };
      let id = steps[at.saturating_sub(PUSH_REACH)..call]
         .iter()
         .rev()
         .find_map(|step| {
            match step.op {
               Op::Store {
                  value,
                  base: to,
                  offset,
                  size: 8,
               } if to == base && offset == slot + 8 => Some(value),
               _ => None,
            }
         });
      if matches!(id, Some(Value::Reg(_))) {
         found.push((push, kind));
      }
   }
   only(found, "the builder's user mention")
}

/// `(links, stride, kind)` from the push of a link: the list's pointer field,
/// the record's size, and the link's place after the range in it.
fn link_list(ix: &Index<'_>, push: &Func<'_>) -> Option<(isize, usize, isize)> {
   let steps = push.steps();
   let stride = steps.iter().find_map(|step| {
      let Native::X86(Mnemonic::Imul) = step.native else {
         return None;
      };
      let code = ix.image.read(step.at, usize::from(step.len))?;
      let insn = Decoder::new(64, code, DecoderOptions::NONE).decode();
      (insn.op_count() == 3 && insn.op2_kind() == OpKind::Immediate8to64)
         .then(|| usize::try_from(insn.immediate(2)).ok())?
   })?;
   // The count's store after the copy.
   let copy = steps.iter().position(|step| rep_movsb(ix, step))?;
   let count = steps[copy..]
      .iter()
      .find_map(|step| step.op.stored_reg())?
      .1;
   // The record's address, loaded for the copy, and the two bounds at its
   // start.
   let (frame, record): (Reg, isize) = steps[..copy].iter().rev().find_map(|step| {
      match step.op {
         Op::Offset { base, offset, .. } if offset < 0 => Some((base, offset)),
         // System V frames can keep it at their very end.
         Op::Move { src, .. } if src == ix.isa.sp() => Some((src, 0)),
         _ => None,
      }
   })?;
   let stores = |at: isize, size: u8| {
      steps.iter().any(|step| {
         match step.op {
            Op::Store {
               base,
               offset,
               size: wide,
               ..
            }
            | Op::VecStore {
               base,
               offset,
               size: wide,
               ..
            } => base == frame && offset == at && wide == size,
            _ => false,
         }
      })
   };
   (stores(record, 8) && stores(record + 8, 8)).then_some((count - 8, stride, 0x10))
}

/// The argument of [`MemberGroup::header`] holding its server's tag, with the
/// id in the next.
pub const GROUP_GUILD: usize = 4;
/// The register Win64 frames address their slots from.
const RBP: Reg = 5;

/// The register `ix`'s frames address their slots from.
const fn frame_reg(ix: &Index<'_>) -> Reg {
   x86_frame(ix.isa.arg(4).is_none()).0
}

/// Where an element ID made of a name and a number keeps the number.
const ID_NUMBER: isize = 0x10;

/// A role's header in the member list.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct MemberGroup {
   /// Takes the role id's text, its length and, from [`GROUP_GUILD`], the
   /// server as an `Option<u64>`.
   pub header: usize,
   /// Its call of `text_color(node, rgba: u32) -> node`, whose color the
   /// role's name and count inherit.
   pub color:  usize,
}

/// [`MemberGroup`], given any copy of `text_color`.
pub fn member_group(ix: &Index<'_>, text_color: usize) -> Found<MemberGroup> {
   let list = ix.source("channel-members/src/mana_member_list.rs");
   let header = ix
      .literal(b"CHANNEL_MEMBERS_A11Y_LABEL")
      .filter(|func| {
         func
            .callers()
            .iter()
            .any(|caller| list.iter().any(|func| func.start == caller.start))
      })
      .one("the member list's role header")?;
   // Win64 has it on the stack, and System V in a register it may spill.
   let seeds = ix.isa.arg(GROUP_GUILD).map(|reg| (reg, 0));
   let steps = seeded_steps(ix, framed_steps(&header), seeds.as_slice());
   let mut spills = Vec::new();
   let takes_server = steps.iter().zip(&regs_of(ix, &steps)).any(|(step, regs)| {
      let held = |reg: Reg| {
         let value = regs[usize::from(reg)];
         arg_offset(value) == Some(0)
            || matches!(value, Val::Spilled { slot, bias: 0 } if spills.contains(&slot))
      };
      match step.op {
         Op::Cmp { reg, value: 0 } => held(reg),
         Op::Test {
            lhs,
            rhs: Value::Reg(rhs),
            ..
         } if lhs == rhs => held(lhs),
         Op::CmpMem {
            base,
            offset,
            size: 8,
            value: 0,
         } => {
            matches!(regs[usize::from(base)], Val::Stack(at) if spills.contains(&(at + offset))
               || stack_arg(ix, at + offset) == Some(GROUP_GUILD))
         },
         Op::Store {
            value: Value::Reg(reg),
            base,
            offset,
            size: 8,
         } if held(reg) => {
            if let Val::Stack(at) = regs[usize::from(base)] {
               spills.push(at + offset);
            }
            false
         },
         _ => false,
      }
   });
   if !takes_server {
      return Err("the role header's server moved".to_owned());
   }
   let convert = ix.func(text_color)?.call(0)?.start;
   let colors = header
      .calls_at()
      .into_iter()
      .filter(|&(_, callee)| {
         ix.func(callee)
            .and_then(|func| func.call(0))
            .is_ok_and(|first| first.start == convert)
      })
      .map(|(site, _)| site)
      .collect();
   Ok(MemberGroup {
      header: header.start,
      color:  only(colors, "the role header's text color")?,
   })
}

/// Asking Discord's store for a role.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct RoleById {
   /// `fn(out: &mut Role, &Store, guild_tag: u64, guild: u64, role: u64)`.
   /// `out` opens with the name's `Arc<str>`, null for no such role.
   pub func:  usize,
   /// Where `out` keeps the color, `0xRRGGBB`.
   pub color: isize,
}

/// [`RoleById`], from the role mentions of prepared messages.
pub fn role_by_id(ix: &Index<'_>) -> Found<RoleById> {
   let prepare = ix
      .source("chat-model/src/prepare.rs")
      .iter()
      .copied()
      .collect::<Vec<_>>();
   let found = callees(ix, &prepare)
      .iter()
      .filter_map(|func| Some((func.start, role_out(ix, func)?)))
      .collect();
   let (func, color) = only(found, "the role lookup")?;
   Ok(RoleById { func, color })
}

/// Where `func` stores the one `u32` of what it returns, if it opens by
/// testing the tag of its third argument and takes five.
fn role_out(ix: &Index<'_>, func: &Func<'_>) -> Option<isize> {
   const OPENING: usize = 24;
   let tag = ix.isa.arg(2)?;
   if stack_arity(ix, func).is_some_and(|args| args != 5) {
      return None;
   }
   let steps = func.flat_steps();
   if !steps.iter().take(OPENING).any(|step| {
      step.op
         == Op::Cmp {
            reg:   tag,
            value: 1,
         }
   }) {
      return None;
   }
   let out = ix.isa.arg(0)?;
   // Windows returns early before the store, where only the walk keeps `out`,
   // and Linux reloads it from a slot, which only `holders` follows.
   let seeded = seeded_steps(ix, steps.clone(), &[(out, 0)]);
   let walked = regs_of(ix, &seeded);
   let walked = &walked[seeded.len() - steps.len()..];
   let colors = steps
      .iter()
      .zip(holders(ix.isa, &steps, out))
      .zip(walked)
      .filter_map(|((step, held), regs)| {
         match step.op {
            Op::Store {
               value: Value::Reg(_),
               base,
               offset,
               size: 4,
            } => {
               pointed(regs[usize::from(base)])
                  .or_else(|| (held & 1 << base != 0).then_some(0))
                  .map(|at| at + offset)
            },
            _ => None,
         }
      })
      .collect();
   only(colors, "the role's color")
      .ok()
      .filter(|&at| at >= 0x10)
}

/// How far into a seeded argument `val` points.
const fn pointed(val: Val) -> Option<isize> {
   match val {
      Val::Stack(at) if at > ARG / 2 => Some(at - ARG),
      _ => None,
   }
}

/// How the message box draws the pill of a user's mention.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct ComposerMention {
   /// The pill, `fn(out, user: u64, guild_tag: u64, guild: u64, ..)`.
   pub pill:   usize,
   /// Its calls of `fn(out: &mut [Hsla; 2], cx) -> out` for the colors of its
   /// text and background, and the ones under the pointer.
   pub colors: [usize; 2],
   /// `fn(out: &mut Color, &Color, hovered: bool, cx) -> out`, which picks
   /// those of a role's pill.
   pub style:  usize,
   /// `fn(out: &mut Color, tag: u32, rgb: u32, cx) -> out`, the role color as
   /// the user's settings have it drawn. A color opens with a tag, 1 for one.
   pub color:  usize,
}

/// [`ComposerMention`], from the pill's tooltip and the role pills around it.
pub fn composer_mention(ix: &Index<'_>) -> Found<ComposerMention> {
   /// The most the function that picks a role pill's colors spans.
   const STYLE_SIZE: usize = 0x80;
   let pill = ix
      .literal(b"text-area-user-mentiontooltip")
      .one("the message box's user mention")?;
   let calls = pill.calls_at();
   let color = ix.isa.arg(1).ok_or("no second argument")?;
   let mut found = Vec::new();
   for &(_, callee) in &calls {
      let callers = ix.func(callee)?.callers();
      for style in callers.iter().filter(|func| func.size() <= STYLE_SIZE) {
         let tests_color = style.steps().iter().any(|step| {
            step.op
               == Op::CmpMem {
                  base:   color,
                  offset: 0,
                  size:   4,
                  value:  1,
               }
         });
         if !tests_color {
            continue;
         }
         let plain = style.calls();
         let colors = calls
            .iter()
            .filter(|(_, callee)| plain.contains(callee))
            .map(|&(site, _)| site)
            .collect::<Vec<_>>();
         if let Ok(colors) = <[usize; 2]>::try_from(colors) {
            found.push((style.start, colors));
         }
      }
   }
   let (style, colors) = only(found, "the role pill's colors")?;
   let fills = ix
      .func(style)?
      .callers()
      .iter()
      .flat_map(|func| fills_of(ix, func, style))
      .collect();
   Ok(ComposerMention {
      pill: pill.start,
      colors,
      style,
      color: only(fills, "the role pill's color")?,
   })
}

/// What `func` fills the slot with that it hands `reader` second.
fn fills_of(ix: &Index<'_>, func: &Func<'_>, reader: usize) -> Vec<usize> {
   let steps = func.flat_steps();
   let passed = |call: usize, arg: usize| {
      let reg = ix.isa.arg(arg)?;
      let last = steps[..call]
         .iter()
         .rev()
         .find(|step| step.writes >> reg & 1 == 1)?;
      match last.op {
         Op::Offset {
            base: RBP, offset, ..
         } => Some(offset),
         _ => None,
      }
   };
   let calls = steps
      .iter()
      .enumerate()
      .filter_map(|(at, step)| Some((at, func.callee(step)?)))
      .collect::<Vec<_>>();
   calls
      .iter()
      .filter(|&&(_, callee)| callee == reader)
      .filter_map(|&(at, _)| {
         let slot = passed(at, 1)?;
         calls
            .iter()
            .rev()
            .skip_while(|&&(later, _)| later >= at)
            .find(|&&(before, _)| passed(before, 0) == Some(slot))
            .map(|&(_, callee)| callee)
      })
      .collect()
}

/// The name of someone in voice, under their channel.
///
/// Its row colors the box around the name with the theme's plain text, or in
/// some states with the color in one of its frame's slots, which the name in
/// it takes too.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct VoiceName {
   /// The row's call of `fn(out, node, &State) -> out` that picks one, where
   /// a state opens with a `&bool` for the slot's color and that slot's
   /// address. The rest are offsets of the row's slots from [`Frame::of`].
   pub site:   usize,
   /// The color, `0xRRGGBBAA`.
   pub color:  isize,
   /// The tag of the server's `Option<u64>`.
   pub server: isize,
   /// The server's id.
   pub guild:  isize,
   pub user:   isize,
}

/// [`VoiceName`], from the row's call that hands the person and the color on
/// and the call before it that takes the color's address.
pub fn voice_name(ix: &Index<'_>) -> Found<VoiceName> {
   const NAME: &[u8] = b"voice-user-name-leaf";
   let row = ix.literal(NAME).one("the voice user row")?;
   let steps = row.flat_steps();
   let frame = frame_reg(ix);
   let user = steps
      .iter()
      .enumerate()
      .find_map(|(at, step)| {
         let Op::Addr { reg, target } = step.op else {
            return None;
         };
         (ix.image.read(target, NAME.len()) == Some(NAME))
            .then(|| id_number(&steps, at, reg, frame))
            .flatten()
      })
      .ok_or("the voice user's id is in no slot")?;
   let calls = steps
      .iter()
      .enumerate()
      .filter(|(_, step)| row.callee(step).is_some())
      .map(|(at, _)| at)
      .collect::<Vec<_>>();
   let people = calls
      .windows(2)
      .filter_map(|pair| person_slots(ix, &steps, pair[0] + 1, pair[1]))
      .collect();
   let (server, guild, color) = only(people, "the voice user's name")?;
   let sites = calls
      .windows(2)
      .filter(|pair| takes_address(&steps[pair[0] + 1..pair[1]], frame, color))
      .filter(|pair| {
         row.callee(&steps[pair[1]])
            .is_some_and(|callee| picks_color(ix, callee))
      })
      .map(|pair| steps[pair[1]].at)
      .collect();
   Ok(VoiceName {
      site: only(sites, "the box of the voice user's name")?,
      color,
      server,
      guild,
      user,
   })
}

/// The slot of `frame` that `steps[at]` finds `reg` loaded from.
fn slot_of(steps: &[Step], at: usize, reg: Reg, frame: Reg) -> Option<isize> {
   let last = steps[..at]
      .iter()
      .rev()
      .find(|step| step.writes >> reg & 1 == 1)?;
   match last.op {
      Op::Load { base, offset, .. } if base == frame => Some(offset),
      _ => None,
   }
}

/// The slot of the number in the element ID whose name `steps[at]` loads into
/// `name`.
fn id_number(steps: &[Step], at: usize, name: Reg, frame: Reg) -> Option<isize> {
   const REACH: usize = 8;
   let stores = (at + 1..steps.len().min(at + REACH))
      .filter_map(|i| {
         match steps[i].op {
            Op::Store {
               value: Value::Reg(reg),
               base,
               offset,
               size: 8,
            } => Some((i, reg, base, offset)),
            _ => None,
         }
      })
      .collect::<Vec<_>>();
   let &(_, _, id, start) = stores.iter().find(|&&(_, reg, ..)| reg == name)?;
   let &(i, number, ..) = stores
      .iter()
      .find(|&&(.., base, offset)| base == id && offset == start + ID_NUMBER)?;
   slot_of(steps, i, number, frame)
}

/// The slots of the server's tag and id and of the color that
/// `steps[from..call]` put into the struct the call takes fifth.
fn person_slots(
   ix: &Index<'_>,
   steps: &[Step],
   from: usize,
   call: usize,
) -> Option<(isize, isize, isize)> {
   /// Where Win64 passes the fifth argument.
   const FIFTH: isize = 0x20;
   let stores = (from..call)
      .filter_map(|i| {
         match steps[i].op {
            Op::Store {
               value: Value::Reg(reg),
               base,
               offset,
               size,
            } => Some((base, offset, size, i, reg)),
            _ => None,
         }
      })
      .collect::<Vec<_>>();
   // System V passes it in a register.
   let person = ix.isa.arg(4).or_else(|| {
      stores
         .iter()
         .find(|&&(base, offset, ..)| base == ix.isa.sp() && offset == FIFTH)
         .map(|&(.., person)| person)
   })?;
   let frame = frame_reg(ix);
   let slot = |at: isize, wide: u8| {
      let &(.., i, reg) = stores
         .iter()
         .find(|&&(base, offset, size, ..)| base == person && offset == at && size == wide)?;
      slot_of(steps, i, reg, frame)
   };
   let colors = stores
      .iter()
      .filter(|&&(base, _, size, ..)| base == person && size == 4)
      .map(|&(_, offset, ..)| offset)
      .collect();
   Some((
      slot(0, 8)?,
      slot(8, 8)?,
      slot(only(colors, "the name's color").ok()?, 4)?,
   ))
}

/// Whether `steps` put the address of `frame`'s `slot` second in a struct.
fn takes_address(steps: &[Step], frame: Reg, slot: isize) -> bool {
   steps.windows(2).any(|pair| {
      matches!(
         (pair[0].op, pair[1].op),
         (
            Op::Offset { reg, base, offset },
            Op::Store { value: Value::Reg(value), offset: 8, size: 8, .. },
         ) if reg == value && base == frame && offset == slot
      )
   })
}

/// Whether `func` tests the bool its third argument first points at.
fn picks_color(ix: &Index<'_>, func: usize) -> bool {
   let (Some(state), Ok(func)) = (ix.isa.arg(2), ix.func(func)) else {
      return false;
   };
   func.steps().windows(2).any(|pair| {
      matches!(
         (pair[0].op, pair[1].op),
         (
            Op::Load { reg, base, offset: 0, size: 8 },
            Op::CmpMem { base: tested, offset: 0, size: 1, value: 0 },
         ) if base == state && tested == reg
      )
   })
}

/// The name of someone in a dialog's list.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct DialogName {
   /// The row's call of `fn(node) -> node` on the name's finished text.
   pub site:   usize,
   /// What holds the person the row is for at `site`.
   pub person: Frame,
   /// Where a person keeps their user id.
   pub user:   isize,
   /// The register that points into the dialog at `site`.
   pub dialog: Frame,
   /// Where from there the dialog keeps its server's `Option<u64>`.
   pub guild:  isize,
}

/// The calls that put a person's name into a row, one after the other.
#[derive(Clone, Copy, PartialEq, Eq)]
struct NameCalls {
   /// `fn(&Person) -> &str`.
   name: usize,
   /// Makes a node of the name.
   text: usize,
   /// `fn(node) -> node`, cutting it to one line.
   line: usize,
}

/// The dialogs' rows, the calls both make for a name, and where a person
/// keeps their user id.
struct Dialogs<'ix> {
   reactor: Func<'ix>,
   voter:   Func<'ix>,
   calls:   NameCalls,
   user:    isize,
}

/// [`DialogName`] of who reacted.
pub fn reactor_name(ix: &Index<'_>) -> Found<DialogName> {
   let dialogs = dialogs(ix)?;
   dialog_name(ix, &dialogs.reactor, &dialogs)
}

/// [`DialogName`] of who voted in a poll.
pub fn voter_name(ix: &Index<'_>) -> Found<DialogName> {
   let dialogs = dialogs(ix)?;
   dialog_name(ix, &dialogs.voter, &dialogs)
}

fn dialogs<'ix>(ix: &'ix Index<'ix>) -> Found<Dialogs<'ix>> {
   const NAME: &[u8] = b"reactor-name";
   let reactor = ix.literal(NAME).one("the reactor row")?;
   let steps = reactor.flat_steps();
   let named = steps
      .iter()
      .position(|step| {
         matches!(step.op, Op::Addr { target, .. } if ix.image.read(target, NAME.len()) == Some(NAME))
      })
      .ok_or("the reactor row loads no name")?;
   let before = steps[..named]
      .iter()
      .filter_map(|step| reactor.callee(step))
      .collect::<Vec<_>>();
   let &[.., name, text, line] = before.as_slice() else {
      return Err("the reactor's name is made in fewer calls".to_owned());
   };
   let calls = NameCalls { name, text, line };
   let voter = ix
      .func(text)?
      .callers()
      .and(&ix.source("chat/src/ui/poll_voters.rs"))
      .one("the poll voter row")?;
   let person = person_at(ix, &steps, &reactor, calls)?;
   let second = ix.isa.arg(1).ok_or("no second argument register")?;
   let voter_calls = voter.calls();
   let users = avatars(ix, &steps, &reactor, person)
      .map(|(_, callee)| callee)
      .filter(|callee| voter_calls.contains(callee))
      .filter_map(|callee| first_word(ix, &ix.func(callee).ok()?, second))
      .collect();
   Ok(Dialogs {
      reactor,
      voter,
      calls,
      user: only(users, "a person's user id")?,
   })
}

/// Where a row keeps its person.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Person {
   Reg(Reg),
   /// A slot at this offset from a System V frame's `rsp`.
   Slot(isize),
}

impl Person {
   /// What `step` copies into `reg`, when that could be a person.
   const fn passed(step: &Step, reg: Reg, sp: Reg) -> Option<Self> {
      match step.op {
         Op::Move { dst, src } if dst == reg => Some(Self::Reg(src)),
         Op::Load {
            reg: dst,
            base,
            offset,
            size: 8,
         } if dst == reg && base == sp => Some(Self::Slot(offset)),
         _ => None,
      }
   }
}

/// The calls `row` hands its person to second, as both rows do to the same
/// avatar lookup, each as its step and callee.
fn avatars<'st>(
   ix: &'st Index<'_>,
   steps: &'st [Step],
   row: &'st Func<'_>,
   person: Person,
) -> impl Iterator<Item = (usize, usize)> + 'st {
   const REACH: usize = 6;
   steps
      .windows(REACH)
      .enumerate()
      .filter(move |(_, window)| {
         ix.isa
            .arg(1)
            .is_some_and(|second| Person::passed(&window[0], second, ix.isa.sp()) == Some(person))
      })
      .filter_map(|(at, window)| {
         window
            .iter()
            .enumerate()
            .find_map(|(i, step)| Some((at + i, row.callee(step)?)))
      })
}

/// Where the first word `func` reads of its argument `arg` is.
fn first_word(ix: &Index<'_>, func: &Func<'_>, arg: Reg) -> Option<isize> {
   let steps = seeded_steps(ix, func.flat_steps(), &[(arg, 0)]);
   steps
      .iter()
      .zip(&regs_of(ix, &steps))
      .find_map(|(step, regs)| {
         match step.op {
            Op::Load {
               base,
               offset,
               size: 8,
               ..
            } => pointed(regs[usize::from(base)]).map(|at| at + offset),
            _ => None,
         }
      })
}

/// The steps of `row` that make the three calls of a name.
fn name_calls(steps: &[Step], row: &Func<'_>, calls: NameCalls) -> Found<[usize; 3]> {
   let made = steps
      .iter()
      .enumerate()
      .filter_map(|(at, step)| Some((at, row.callee(step)?)))
      .collect::<Vec<_>>();
   let found = made
      .windows(3)
      .filter(|three| {
         three[0].1 == calls.name && three[1].1 == calls.text && three[2].1 == calls.line
      })
      .map(|three| [three[0].0, three[1].0, three[2].0])
      .collect();
   only(found, "the row's name")
}

/// What `row` asks the name of, when it still holds the person once the name
/// is made.
fn person_at(ix: &Index<'_>, steps: &[Step], row: &Func<'_>, calls: NameCalls) -> Found<Person> {
   let this = ix.isa.arg(0).ok_or("no first argument register")?;
   let [name, _, line] = name_calls(steps, row, calls)?;
   let person = steps[..name]
      .iter()
      .rev()
      .take_while(|step| !flow::calls(step))
      .find_map(|step| Person::passed(step, this, ix.isa.sp()))
      .ok_or("the row's person is in no register or slot")?;
   if steps[name..line].iter().all(|step| {
      match person {
         Person::Reg(reg) => step.writes >> reg & 1 == 0,
         Person::Slot(slot) => {
            !matches!(step.op, Op::Store { base, offset, .. }
               if base == ix.isa.sp() && offset == slot)
         },
      }
   }) {
      Ok(person)
   } else {
      Err("the row's person does not outlive its name".to_owned())
   }
}

/// `steps` without the other cases of a jump table that `steps[at]` is in one
/// of, as a walk takes each for what comes after the one before it.
fn only_case(steps: &[Step], at: usize) -> Vec<Step> {
   let Some(table) = steps[..at].iter().position(flow::jumps_away) else {
      return steps.to_vec();
   };
   let reached = |to: usize| {
      steps
         .iter()
         .any(|step| matches!(step.op, Op::Branch(target) | Op::Jump(target) if target == to))
   };
   let case = (table + 1..=at)
      .rev()
      .find(|&start| {
         let before = &steps[start - 1];
         (matches!(before.op, Op::Jump(_) | Op::Ret) || flow::jumps_away(before))
            && !reached(steps[start].at)
      })
      .unwrap_or(table + 1);
   [&steps[..=table], &steps[case..]].concat()
}

fn dialog_name(ix: &Index<'_>, row: &Func<'_>, dialogs: &Dialogs<'_>) -> Found<DialogName> {
   let this = ix.isa.arg(1).ok_or("no second argument register")?;
   let steps = row.flat_steps();
   let [.., line] = name_calls(&steps, row, dialogs.calls)?;
   // A seed goes in front of the steps.
   let steps = seeded_steps(ix, only_case(&steps, line), &[(this, 0)]);
   let regs = regs_of(ix, &steps);
   let person = person_at(ix, &steps, row, dialogs.calls)?;
   let [.., line] = name_calls(&steps, row, dialogs.calls)?;
   let (dialog, into) = SAVED
      .iter()
      .find_map(|&(reg, register)| Some((register, pointed(regs[line][usize::from(reg)])?)))
      .ok_or("the dialog is in no register")?;
   // The server's tag and id are kept for the avatar, one after the other.
   let kept = |at: usize| {
      let (
         Op::Load {
            reg,
            base,
            offset,
            size: 8,
         },
         Op::Store {
            value: Value::Reg(value),
            size: 8,
            ..
         },
      ) = (steps.get(at)?.op, steps.get(at + 1)?.op)
      else {
         return None;
      };
      let from = pointed(regs[at][usize::from(base)])?;
      (reg == value).then_some(from + offset)
   };
   // Linux keeps the tag in a register until it hands it over.
   let tag = ix.isa.arg(2).ok_or("no third argument register")?;
   let handed = avatars(ix, &steps, row, person).filter_map(|(at, _)| {
      match regs[at][usize::from(tag)] {
         Val::Spilled { slot, bias: 0 } => pointed(Val::Stack(slot)),
         _ => None,
      }
   });
   let guilds = (0..line)
      .filter_map(|at| kept(at).filter(|&tag| kept(at + 2) == Some(tag + 8)))
      .chain(handed)
      .collect();
   let person = match person {
      Person::Reg(reg) => {
         SAVED
            .iter()
            .find(|&&(saved, _)| saved == reg)
            .map(|&(_, register)| Frame::Reg(register))
            .ok_or("calls do not keep the row's person")?
      },
      Person::Slot(slot) => {
         Frame::Slot(i32::try_from(slot).map_err(|err| format!("the row's person: {err}"))?)
      },
   };
   Ok(DialogName {
      site: steps[line].at,
      person,
      user:   dialogs.user,
      dialog: Frame::Reg(dialog),
      guild:  only(guilds, "the dialog's server")? - into,
   })
}
