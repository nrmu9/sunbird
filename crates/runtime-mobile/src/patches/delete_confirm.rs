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
use phoenix_wire::Value;

use crate::patches::{
   HIDDEN,
   Patches,
   Place,
   aids,
   events,
   tweak::Holds,
   worker::{
      Job,
      press_context,
      queued,
   },
};

/// Plugins holding the tweak.
pub static HOLDS: Holds = Holds::new();
/// How long Delete's question is waited for.
const WINDOW: Duration = Duration::from_secs(2);

/// A press on Delete in the menu of the message at `on`.
pub struct Pressed {
   at: Instant,
   on: Place,
}

/// Discord asking whether to delete `message`, hidden.
pub struct Question {
   /// The message whose Delete was pressed.
   pressed: Place,
   message: String,
   yes:     i32,
   modal:   i32,
}

impl Question {
   /// Presses Delete, or shows the question when it is about another message,
   /// like one edited to nothing, or no plugin wants it answered anymore.
   pub fn answer(self) -> Vec<Op> {
      let asked = press_context(&self.pressed).message_id;
      if asked.as_deref() == Some(&self.message)
         && HOLDS.any()
         && events::dispatch_event(self.yes, Prop::PRESS.key(), &Value::Obj(Vec::new()))
      {
         return Vec::new();
      }
      log::warn!("patches: Delete's question was not answered, so it shows");
      vec![Op::Update {
         id:    self.modal,
         props: shown(true),
      }]
   }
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
      if HOLDS.any()
         && self.mirror.accessibility_id(node) == Some(aids::MESSAGE_DELETE)
         && let Some(on) = self.seen.menu_on.clone()
      {
         self.delete_pressed = Some(Pressed {
            at: Instant::now(),
            on,
         });
      }
   }

   pub fn answer_delete(
      &mut self,
      named: &[i32],
      patch_ops: &mut HashMap<i32, (Props, Vec<String>)>,
   ) {
      if self.delete_pressed.is_none() {
         return;
      }
      let question = named.iter().find_map(|&id| {
         let aid = self.mirror.accessibility_id(id)?;
         Some((
            id,
            aid.strip_prefix(aids::DELETE_QUESTION_PREFIX)?.to_owned(),
         ))
      });
      let Some((question, message)) = question else {
         return;
      };
      let Some(pressed) = self
         .delete_pressed
         .take()
         .filter(|pressed| pressed.at.elapsed() <= WINDOW)
      else {
         return;
      };
      let mut modal = question;
      while self.mirror.kind(modal) != Some(&ViewKind::Modal) {
         let Some(parent) = self.mirror.parent(modal) else {
            return;
         };
         modal = parent;
      }
      let Some(yes) = self.mirror.find_down(
         question,
         &|aid| aid.starts_with(aids::ALERT_ACTION_PREFIX),
         8,
      ) else {
         return;
      };
      // Hidden only once something will answer or show it.
      if queued(Job::ConfirmDelete(Question {
         pressed: pressed.on,
         message,
         yes,
         modal,
      })) {
         patch_ops.entry(modal).or_default().0.extend(shown(false));
      }
   }
}
