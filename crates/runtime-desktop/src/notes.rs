//! Notes under messages, for `ui.add-message-note`: what a plugin answered,
//! made ready to draw on the worker that asked it, and presses on its links.

use std::sync::{
   Arc,
   LazyLock,
   Mutex,
   PoisonError,
};

use phoenix_runtime::{
   Note,
   NoteRun,
};

use crate::{
   cache::BoundedCache,
   markup::{
      self,
      spoiler_key,
   },
};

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
   /// `token` is what [`press`] takes.
   Link {
      text:  String,
      token: u64,
   },
}

/// The decorator, message and link of each token drawn lately.
static LINKS: LazyLock<Mutex<BoundedCache<(u64, u64, u32)>>> =
   LazyLock::new(|| Mutex::new(BoundedCache::new(4096)));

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
               let token =
                  spoiler_key(message, usize::try_from(note.decorator).ok()?, *id as usize);
               LINKS
                  .lock()
                  .unwrap_or_else(PoisonError::into_inner)
                  .insert(token, (note.decorator, message, *id));
               Run::Link {
                  text: text.clone(),
                  token,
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

/// Tells the plugin about a press on the link drawn with `token`.
pub fn press(token: u64) {
   let link = LINKS
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .get(token)
      .copied();
   if let Some((decorator, message, link)) = link {
      phoenix_runtime::wasm_note_press(decorator, message, link);
   }
}
