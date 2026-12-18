use phoenix_runtime::Decoration;
use plugin_harness::{
   App,
   Event,
   Host,
   Message,
   scenario,
};

/// What the logger draws under message `id`, wherever this client takes it.
fn under(app: &App, id: u64) -> Vec<String> {
   [Decoration::MessageContentMarkup, Decoration::MessageContent]
      .into_iter()
      .flat_map(|spot| app.decorations(spot, id))
      .map(|rendered| rendered.text())
      .collect()
}

/// Whether `app` is a client the toolbar, the earlier versions, the gray
/// pictures and the folds are hooked on.
fn on_x86(app: &App) -> bool {
   matches!(app.host(), Host::Linux | Host::Windows)
}

scenario!(keeps_a_message_a_placeholder_reuses_the_id_of, |app| {
   assert!(app.receive(Event::MessageCreate, &Message::new(900).saying("secret")).is_some());

   let placeholder = Message::new(901).saying("** **").nonce(900).silent();
   assert!(app.receive(Event::MessageCreate, &placeholder).is_none());
   assert!(app.receive(Event::MessageDelete, &Message::new(901)).is_none());
   let _ = app.receive(Event::MessageDelete, &Message::new(900));

   assert!(under(app, 900).iter().any(|text| text.starts_with("Silently deleted")));
   assert!(app.toasts().iter().any(|toast| toast.contains("silent delete")));
});

scenario!(shows_each_version_of_an_edited_message, |app| {
   let _ = app.receive(Event::MessageCreate, &Message::new(900).saying("a"));
   let _ = app.receive(Event::MessageUpdate, &Message::new(900).saying("ab"));
   let _ = app.receive(Event::MessageUpdate, &Message::new(900).saying("abc"));
   if !on_x86(app) {
      return;
   }

   let above: Vec<_> = app
      .decorations(Decoration::MessageEdits, 900)
      .iter()
      .flat_map(|rendered| rendered.pieces.iter().map(|piece| piece.text.clone()))
      .collect();
   assert_eq!(above, ["a", "ab"]);

   app.click_edited(900);
   let page = app.page();
   assert_eq!(page.title(), "Message Edit History");
   assert_eq!(page.texts(), ["abc"]);
});

scenario!(shows_edits_in_chat_only_when_asked, |app| {
   let _ = app.receive(Event::MessageCreate, &Message::new(900).saying("a"));
   let _ = app.receive(Event::MessageUpdate, &Message::new(900).saying("ab"));
   let drawn = |app: &App| {
      !under(app, 900).is_empty() || !app.decorations(Decoration::MessageEdits, 900).is_empty()
   };

   assert!(drawn(app));
   app.setting("inlineEdits").switch(false);
   assert!(!drawn(app));
});

scenario!(clears_a_message_from_its_toolbar, |app| {
   if !on_x86(app) {
      return;
   }
   let [edited, deleted] = [900, 901].map(|id| Message::new(id).saying("a"));
   for message in [&edited, &deleted] {
      let _ = app.receive(Event::MessageCreate, message);
   }
   let clear = app.message_button();
   assert!(!clear.shown_on(&edited) && !clear.shown_on(&deleted));

   let _ = app.receive(Event::MessageUpdate, &Message::new(900).saying("ab"));
   let _ = app.receive(Event::MessageDelete, &deleted);
   assert!(clear.shown_on(&edited) && clear.shown_on(&deleted));
   // Discord's own buttons do nothing on a message it deleted.
   let bare = |id| !app.decorations(Decoration::MessageToolbar, id).is_empty();
   assert!(!bare(900) && bare(901));

   clear.press(&edited);
   assert!(!clear.shown_on(&edited));
});

scenario!(grays_the_pictures_of_a_deleted_message, |app| {
   if !on_x86(app) {
      return;
   }
   let gray = |id| !app.decorations(Decoration::MessageMedia, id).is_empty();
   for id in [900, 901] {
      let _ = app.receive(Event::MessageCreate, &Message::new(id).saying("a"));
   }
   let _ = app.receive(Event::MessageDelete, &Message::new(901));
   assert!(!gray(900) && gray(901));
});

scenario!(folds_deleted_messages_only_when_asked, |app| {
   if !on_x86(app) {
      return;
   }
   let channel = app.server().channel().id();
   let message = |id| Message::new(id).saying("a").in_channel(channel);
   for id in [900, 901, 902] {
      let _ = app.receive(Event::MessageCreate, &message(id));
   }
   let _ = app.receive(Event::MessageDelete, &message(901));
   assert!(!app.folded(901));

   app.setting("collapseDeleted").switch(true);
   assert!(!app.folded(900) && app.folded(901));
   let _ = app.receive(Event::MessageDelete, &message(902));
   assert!(app.folded(902));

   app.setting("ignoreChannels").text(&channel.to_string());
   assert!(!app.folded(901));
   app.setting("ignoreChannels").text("");
   assert!(app.folded(901));
   app.setting("collapseDeleted").switch(false);
   assert!(!app.folded(901));
});

scenario!(clears_the_log_of_one_chat, |app| {
   let server = app.server();
   let (kept, cleared) = (server.channel(), server.channel());
   for (id, channel) in [(900, kept), (901, cleared)] {
      let message = Message::new(id).saying("secret").in_channel(channel.id());
      let _ = app.receive(Event::MessageCreate, &message);
      let _ = app.receive(Event::MessageDelete, &message);
   }
   let clear = app
      .channel_actions()
      .into_iter()
      .find(|row| row.label() == "Clear Message Log")
      .expect("the menu has a row to clear the log");

   // Under the message on phones, its text recolored on Desktop.
   let marked = |id| {
      [
         Decoration::MessageContentMarkup,
         Decoration::MessageContent,
         Decoration::MessageText,
      ]
      .into_iter()
      .any(|spot| !app.decorations(spot, id).is_empty())
   };
   assert!(clear.shown_on(cleared) && marked(901));
   clear.press(cleared);
   assert!(!clear.shown_on(cleared) && !marked(901));
   assert!(clear.shown_on(kept) && marked(900));
});

scenario!(clears_the_log_of_a_dm_from_its_person, |app| {
   // Phones take no rows in a person's menu.
   if matches!(app.host(), Host::Android | Host::Ios) {
      assert!(app.user_actions().is_empty());
      return;
   }
   // Opened after the plugin started.
   let (friend, stranger) = (app.user(), app.user());
   let dm = app.dm_with(friend);
   let clear = app
      .user_actions()
      .into_iter()
      .find(|row| row.label() == "Clear Message Log")
      .expect("the menu has a row to clear the log");
   assert!(!clear.shown_on(friend));

   let message = Message::new(900)
      .saying("secret")
      .by(friend.id())
      .in_channel(dm.id());
   let _ = app.receive(Event::MessageCreate, &message);
   let _ = app.receive(Event::MessageDelete, &message);
   assert!(clear.shown_on(friend) && !clear.shown_on(stranger));
   clear.press(friend);
   assert!(!clear.shown_on(friend));
});

scenario!(drops_a_placeholder_for_a_message_it_never_saw, |app| {
   // A 2018 snowflake, long before the send.
   let placeholder = Message::new(901).saying("*_~`").nonce(100_000_000_000 << 22).silent();
   assert!(app.receive(Event::MessageCreate, &placeholder).is_none());
});

scenario!(keeps_ordinary_and_switched_off_sends, |app| {
   assert!(app.receive(Event::MessageCreate, &Message::new(900).saying("secret")).is_some());
   // Text after a stale nonce is a real message, not a placeholder.
   let old = Message::new(902).saying("hi").nonce(100_000_000_000 << 22).silent();
   assert!(app.receive(Event::MessageCreate, &old).is_some());

   app.setting("blockSilent").switch(false);
   let placeholder = Message::new(901).saying("** **").nonce(900).silent();
   assert!(app.receive(Event::MessageCreate, &placeholder).is_some());
   let _ = app.receive(Event::MessageDelete, &Message::new(900));
   assert!(under(app, 900).iter().all(|text| !text.starts_with("Silently")));
});
