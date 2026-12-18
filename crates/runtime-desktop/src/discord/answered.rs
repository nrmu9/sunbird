//! Lets a response hook answer in a failed request's place, status and all,
//! on builds that stream the body.
//!
//! The status goes out with the head, ahead of the body the hooks read, so a
//! failed response is held back until its body has ended and the hooks ran. A
//! `dyn Future` around Discord's own does the holding, and everything else
//! passes through it as it comes.

use std::{
   ffi::c_void,
   ptr,
};

use super::{
   INSTALLED,
   RawPinnedFuture,
   StreamedPollFn,
   StreamedResult,
   body_stream,
   deferred::{
      Vtable,
      inner_poll,
      pending_streamed,
   },
   outgoing,
};

/// The first status that is a failure.
const FAILURE: u16 = 400;

struct Answered {
   inner: RawPinnedFuture,
   /// Where a result keeps its `u16` status.
   at:    usize,
   /// A failed response whose body has not ended.
   held:  Option<StreamedResult>,
}

// Size 0 keeps Discord from freeing the box with its allocator, `drop` frees
// it with ours.
static VTABLE: Vtable<StreamedPollFn> = Vtable {
   drop,
   size: 0,
   align: 1,
   poll,
};

/// Wraps `inner`, a future `send` made whose response the hooks read.
pub fn wrap(inner: RawPinnedFuture, at: usize) -> RawPinnedFuture {
   RawPinnedFuture {
      data:   Box::into_raw(Box::new(Answered {
         inner,
         at,
         held: None,
      }))
      .cast(),
      vtable: (&raw const VTABLE).cast(),
   }
}

unsafe fn poll(this: *mut c_void, cx: *mut c_void) -> StreamedResult {
   // SAFETY: Discord polls the box `wrap` made.
   let answered = unsafe { &mut *this.cast::<Answered>() };
   let mut result = answered.held.take().unwrap_or_else(|| {
      // SAFETY: Discord's own future, polled with Discord's context, which is
      // done once it hands a response over to be held.
      unsafe { inner_poll::<StreamedPollFn>(answered.inner)(answered.inner.data, cx) }
   });
   if !result.is_response() {
      return result;
   }
   // SAFETY: the locator saw `poll` store the status there, inside the result.
   let status = unsafe {
      ptr::from_mut(&mut result)
         .byte_add(answered.at)
         .cast::<u16>()
   };
   // SAFETY: as above.
   if unsafe { status.read() } < FAILURE {
      return result;
   }
   let Some(stream) = body_stream::hooked(&result) else {
      return result;
   };
   // SAFETY: the hooked stream the result owns, with Discord's context.
   match unsafe { body_stream::settle(stream, cx) } {
      None => {
         answered.held = Some(result);
         pending_streamed()
      },
      Some(answer) => {
         if let Ok(answer) = u16::try_from(answer) {
            // SAFETY: as above.
            unsafe { status.write(answer) };
         }
         result
      },
   }
}

unsafe fn drop(this: *mut c_void) {
   // SAFETY: `this` is the box `wrap` leaked, dropped once.
   let mut answered = unsafe { Box::from_raw(this.cast::<Answered>()) };
   // Without Discord's drop for a response, one cancelled halfway leaks.
   if let Some(mut result) = answered.held.take()
      && let Some(drop) = outgoing::response_drop()
   {
      // SAFETY: the held response is owned here and dropped once.
      unsafe { drop((&raw mut result).cast()) };
   }
   let inner = answered.inner;
   // SAFETY: every `dyn` vtable opens with drop, size and align.
   let vtable = unsafe { &*inner.vtable.cast::<Vtable<StreamedPollFn>>() };
   // SAFETY: drops Discord's future in place, once.
   unsafe { (vtable.drop)(inner.data) };
   if vtable.size > 0
      && let Some(dealloc) = INSTALLED.get().and_then(|installed| installed.host_dealloc)
   {
      // SAFETY: Discord boxed the future with its own allocator at this size
      // and alignment.
      unsafe { dealloc(inner.data.cast(), vtable.size, vtable.align) };
   }
}
