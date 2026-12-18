//! Notes under messages, for `ui.add-message-note`: what a plugin answered,
//! made ready to draw on the worker that asked it.

use std::sync::Arc;

use phoenix_runtime::{
   Note,
   NoteRun,
};

use crate::markup;

/// A [`Note`] as [`crate::gpui::wrap_with_accessories`] draws it.
#[derive(Debug, PartialEq, Eq)]
pub struct Prepared {
   pub runs:   Vec<Run>,
   pub italic: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Run {
   Text(String),
   Markup(Arc<markup::Prepared>),
   /// An icon's asset path.
   Icon(&'static str),
   Link {
      text:   String,
      target: LinkTarget,
   },
}

/// The link a press is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkTarget {
   pub decorator: u64,
   pub message:   u64,
   pub id:        u32,
}

/// `note` under message `message`, or `None` when nothing of it is drawn.
pub fn prepare(note: &Note, message: u64) -> Option<Arc<Prepared>> {
   let runs = note
      .runs
      .iter()
      .filter_map(|run| {
         Some(match run {
            NoteRun::Text(text) => Run::Text(text.clone()),
            NoteRun::Markup(text) => Run::Markup(markup::prepare(text, message)?),
            NoteRun::Icon(icon) => Run::Icon(crate::icons::path(icon)?),
            NoteRun::Link { text, id } => {
               Run::Link {
                  text:   text.clone(),
                  target: LinkTarget {
                     decorator: note.decorator,
                     message,
                     id: *id,
                  },
               }
            },
         })
      })
      .collect::<Vec<_>>();
   (!runs.is_empty()).then(|| {
      Arc::new(Prepared {
         runs,
         italic: note.italic,
      })
   })
}
