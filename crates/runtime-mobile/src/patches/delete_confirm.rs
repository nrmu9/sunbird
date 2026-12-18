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
   Props,
   ViewKind,
   prop,
};
use phoenix_wire::Value;

use crate::patches::{
   HIDDEN,
   Patches,
   aids,
   tweak::Holds,
   worker::{
      Job,
      queue,
   },
};

/// Plugins holding the tweak.
pub static HOLDS: Holds = Holds::new();
/// How long Delete's question is waited for.
const WINDOW: Duration = Duration::from_secs(2);

impl Patches {
   /// Notes a press on the message menu's Delete, whose question
   /// [`Self::answer_delete`] then answers. Emptying a message you edit asks
   /// the same one, which stays.
   pub fn delete_pressed(&mut self, node: i32) {
      if HOLDS.any() && self.mirror.accessibility_id(node) == Some(aids::MESSAGE_DELETE) {
         self.delete_pressed = Some(Instant::now());
      }
   }

   pub fn answer_delete(
      &mut self,
      named: &[i32],
      patch_ops: &mut HashMap<i32, (Props, Vec<String>)>,
   ) {
      if self.delete_pressed.is_none_or(|at| at.elapsed() > WINDOW) {
         return;
      }
      let question = named.iter().copied().find(|id| {
         self
            .mirror
            .accessibility_id(*id)
            .is_some_and(|aid| aid.starts_with(aids::DELETE_QUESTION_PREFIX))
      });
      let Some(question) = question else {
         return;
      };
      self.delete_pressed = None;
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
      patch_ops.entry(modal).or_default().0.extend([
         (HIDDEN, Value::Bool(true)),
         (prop!("opacity"), Value::F64(0.0)),
      ]);
      queue(Job::ConfirmDelete { yes, modal });
   }
}
