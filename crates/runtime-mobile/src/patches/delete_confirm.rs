//! Deleting messages without Discord's confirmation, for
//! `Tweak::NoDeleteConfirm`: the question its own Delete row asks opens hidden
//! and is answered.

use std::{
   collections::HashMap,
   time::{
      Duration,
      Instant,
   },
};

use phoenix_ui_mobile::{
   Op,
   Prop,
   Props,
   ViewKind,
   prop,
};
use phoenix_wire::{
   Value,
   encode_view_event,
};

use crate::{
   bridge,
   patches::{
      HIDDEN,
      Patches,
      Place,
      aids,
      nodes,
      patches,
      tweak::Holds,
      worker::{
         Job,
         press_context,
         try_queue,
      },
   },
};

/// Plugins holding the tweak.
pub static HOLDS: Holds = Holds::new();
/// Includes time spent waiting for the worker.
const WINDOW: Duration = Duration::from_secs(2);

/// A press on Delete in the menu of the message at `on`.
pub struct Pressed {
   at: Instant,
   on: Place,
}

/// Discord asking whether to delete `message`, hidden.
pub struct Question {
   pressed: Pressed,
   message: String,
   node:    i32,
   modal:   i32,
}

impl Question {
   pub fn answer(self) -> Vec<Op> {
      let matches = match &self.pressed.on {
         Place::Message(id) => *id == self.message,
         on => press_context(on).message_id.as_ref() == Some(&self.message),
      };
      let modal = self.modal;
      if matches {
         // The bridge queues events. Send a one-use plugin node so only the
         // guest thread can turn this into a real press, after checking again.
         let id = {
            let mut state = patches();
            let id = state.next_id;
            state.next_id += 1;
            state.confirmations.insert(id, self);
            id
         };
         if bridge::inject(&press(id)) {
            return Vec::new();
         }
         patches().confirmations.remove(&id);
      }
      vec![Op::Update {
         id:    modal,
         props: shown(true),
      }]
   }

   pub(super) fn confirm(&self, state: &Patches, frames: &mut Vec<Vec<u8>>) {
      if state.delete_modal(self.node) != Some(self.modal)
         || state.delete_message(self.node) != Some(&self.message)
      {
         return;
      }
      if self.pressed.at.elapsed() <= WINDOW
         && HOLDS.any()
         && let Some(yes) = state.mirror.find_down(
            self.node,
            &|aid| aid.starts_with(aids::ALERT_ACTION_PREFIX),
            8,
         )
      {
         frames.push(press(yes));
      } else {
         nodes::update_node(self.modal, shown(true));
      }
   }
}

fn press(node: i32) -> Vec<u8> {
   encode_view_event(node, Prop::PRESS.key(), &Value::Obj(Vec::new()))
}

fn shown(on: bool) -> Props {
   vec![
      (HIDDEN, Value::Bool(!on)),
      (prop!("opacity"), Value::F64(if on { 1.0 } else { 0.0 })),
   ]
}

impl Patches {
   /// Notes a press on the message menu's Delete, whose question
   /// [`Self::answer_delete`] then answers.
   pub fn delete_pressed(&mut self, node: i32) {
      if self.mirror.accessibility_id(node) == Some(aids::MESSAGE_DELETE) {
         self.delete_pressed = self.seen.menu_on.clone().filter(|_| HOLDS.any()).map(|on| {
            Pressed {
               at: Instant::now(),
               on,
            }
         });
      }
   }

   fn delete_message(&self, node: i32) -> Option<&str> {
      aids::snowflake(
         self.mirror.accessibility_id(node)?,
         aids::DELETE_QUESTION_PREFIX,
      )
   }

   fn delete_modal(&self, node: i32) -> Option<i32> {
      std::iter::successors(Some(node), |&id| self.mirror.parent(id))
         .take(40)
         .find(|&id| self.mirror.kind(id) == Some(&ViewKind::Modal))
   }

   fn question(&mut self, named: &[i32]) -> Option<Question> {
      self.delete_pressed.as_ref()?;
      let (node, message) = named
         .iter()
         .find_map(|&id| Some((id, self.delete_message(id)?.to_owned())))?;
      let pressed = self.delete_pressed.take()?;
      if pressed.at.elapsed() > WINDOW || !HOLDS.any() {
         return None;
      }
      Some(Question {
         pressed,
         message,
         node,
         modal: self.delete_modal(node)?,
      })
   }

   pub fn answer_delete(
      &mut self,
      named: &[i32],
      patch_ops: &mut HashMap<i32, (Props, Vec<String>)>,
   ) {
      if let Some(question) = self.question(named) {
         let modal = question.modal;
         if try_queue(Job::ConfirmDelete(question)) {
            patch_ops.entry(modal).or_default().0.extend(shown(false));
         }
      }
   }
}
