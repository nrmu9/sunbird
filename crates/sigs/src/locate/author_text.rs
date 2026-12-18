//! The author's name as text in message headers and reply previews.
//!
//! Both build one node that opens the profile, set its color with the same
//! setter, and then add the name to it with `child_node`: a new node holding
//! the text, or one made elsewhere for a gradient or styled name.

use crate::{
   Found,
   index::{
      Index,
      Op,
      Reg,
      Step,
      flow::{
         self,
         Val,
      },
   },
   locate::{
      header::{
         MessageHeader,
         NodeText,
         feeder,
      },
      regs_of,
      rows,
   },
   one,
   only,
};

/// The element ID of a styled name, which only the reply preview loads.
const REPLY_NAME: &[u8] = b"reply-styled-name";

/// The `child_node(name, text) -> name` calls adding a name's text, one per
/// way Discord draws it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AuthorText {
   pub adds:  Vec<usize>,
   /// The setter of the name's color, called right before.
   pub color: usize,
   /// The call cloning the name for the node's second child, which holds what
   /// selecting the name copies and is what the node's box is measured by.
   /// `None` in previews, which have no such child.
   pub copy:  Option<usize>,
}

/// The name in message headers, from the producer their builders share.
pub fn header(ix: &Index<'_>, header: &MessageHeader, text: &NodeText) -> Found<AuthorText> {
   let producer = header
      .shared_producer()
      .ok_or("the headers share no name producer")?;
   let steps = ix.func(producer)?.flat_steps();
   let plain = plain_add(ix, &steps, 0, header.child_node, text.new)?;
   let node = ix.isa.arg(0).ok_or("no argument registers")?;
   let (colored, color) =
      feeder(ix.isa, &steps, plain, node).ok_or("no call makes the header's name")?;
   Ok(AuthorText {
      adds: adds(ix, &steps, colored, plain, header.child_node)?,
      color,
      copy: Some(copy(ix, &steps, plain)?),
   })
}

/// The name in reply previews, which is colored with `color`.
pub fn reply(
   ix: &Index<'_>,
   header: &MessageHeader,
   text: &NodeText,
   color: usize,
) -> Found<AuthorText> {
   let builders = ix
      .text(REPLY_NAME)
      .iter()
      .flat_map(|&id| ix.loaders(id..id + 1).into_iter().map(|func| func.start))
      .collect();
   let builder = only(builders, "reply preview")?;
   let steps = ix.func(builder)?.flat_steps();
   let colored = steps
      .iter()
      .enumerate()
      .filter(|(_, step)| step.op == Op::Call(color))
      .map(|(at, _)| at)
      .collect::<Vec<_>>();
   let colored = one("reply name color", &colored)?;
   let plain = plain_add(ix, &steps, colored, header.child_node, text.new)?;
   Ok(AuthorText {
      adds: adds(ix, &steps, colored, plain, header.child_node)?,
      color,
      copy: None,
   })
}

/// The call after `plain` cloning the name the way the text added there was
/// cloned, into what the next call takes as its third argument.
fn copy(ix: &Index<'_>, steps: &[Step], plain: usize) -> Found<usize> {
   let (Some(out), Some(second), Some(third)) = (ix.isa.arg(0), ix.isa.arg(1), ix.isa.arg(2))
   else {
      return Err("no argument registers".to_owned());
   };
   let regs = regs_of(ix, steps);
   let into = |at: usize, reg: Reg| &regs[at][usize::from(reg)];
   let (push, _) = feeder(ix.isa, steps, plain, second).ok_or("no call gives the name text")?;
   let clone = (0..push)
      .rev()
      .filter(|&at| into(at, out) == into(push, second))
      .find_map(|at| {
         match steps[at].op {
            Op::Call(callee) => Some(callee),
            _ => None,
         }
      })
      .ok_or("the name text is cloned nowhere")?;
   let calls = (plain + 1..steps.len())
      .filter(|&at| flow::calls(&steps[at]))
      .take(2)
      .collect::<Vec<_>>();
   match calls[..] {
      [copy, taker]
         if steps[copy].op == Op::Call(clone)
            && matches!(into(copy, out), Val::Stack(_))
            && into(copy, out) == into(taker, third)
            && rows::hookable(ix, &steps[copy]) =>
      {
         Ok(steps[copy].at)
      },
      _ => Err("the name is not cloned for its second child".to_owned()),
   }
}

/// The first `child_node` call from `from` on whose child is a new node that
/// was just handed text from the stack.
fn plain_add(
   ix: &Index<'_>,
   steps: &[Step],
   from: usize,
   child_node: usize,
   node_new: usize,
) -> Found<usize> {
   /// The calls between making the node and giving it text.
   const CHAIN: usize = 3;
   let isa = ix.isa;
   let (Some(node), Some(second)) = (isa.arg(0), isa.arg(1)) else {
      return Err("no argument registers".to_owned());
   };
   let regs = regs_of(ix, steps);
   let opens = |callee: usize| callee == node_new || first_call(ix, callee) == Some(node_new);
   (from..steps.len())
      .filter(|&at| steps[at].op == Op::Call(child_node))
      .find(|&at| {
         let Some((mut fed, push)) = feeder(isa, steps, at, second) else {
            return false;
         };
         if push == child_node || !matches!(regs[fed][usize::from(second)], Val::Stack(_)) {
            return false;
         }
         for _ in 0..CHAIN {
            let Some((before, callee)) = feeder(isa, steps, fed, node) else {
               return false;
            };
            if opens(callee) {
               return true;
            }
            fed = before;
         }
         false
      })
      .ok_or_else(|| "no name text is added".to_owned())
}

/// The first function `func` calls.
fn first_call(ix: &Index<'_>, func: usize) -> Option<usize> {
   ix.func(func).ok()?.steps().iter().find_map(|step| {
      match step.op {
         Op::Call(callee) => Some(callee),
         _ => None,
      }
   })
}

/// The `child_node` calls after `steps[colored]` up to the one at `plain` that
/// add to the same node it does, which the builder keeps in one register.
fn adds(
   ix: &Index<'_>,
   steps: &[Step],
   colored: usize,
   plain: usize,
   child_node: usize,
) -> Found<Vec<usize>> {
   let name = added_to(ix, steps, plain).ok_or("the name's node is in no register")?;
   let adds = (colored + 1..=plain)
      .filter(|&at| steps[at].op == Op::Call(child_node) && added_to(ix, steps, at) == Some(name))
      .map(|at| &steps[at])
      .collect::<Vec<_>>();
   if let Some(add) = adds.iter().find(|step| !rows::hookable(ix, step)) {
      return Err(format!("the name add at {:#x} cannot be hooked", add.at));
   }
   Ok(adds.into_iter().map(|step| step.at).collect())
}

/// The register moved into the first argument of the call `steps[at]`.
fn added_to(ix: &Index<'_>, steps: &[Step], at: usize) -> Option<Reg> {
   let node = ix.isa.arg(0)?;
   steps[..at]
      .iter()
      .rev()
      .take_while(|step| !flow::calls(step))
      .find_map(|step| {
         match step.op {
            Op::Move { dst, src } if dst == node => Some(src),
            _ => None,
         }
      })
}
