use phoenix_runtime::Decoration;
use plugin_harness::{
   App,
   Channel,
   Host,
   Server,
   User,
   scenario,
};

/// What the plugin draws at `spot` for `id`, as one text.
fn written(app: &App, spot: Decoration, id: u64) -> Vec<String> {
   app.decorations(spot, id)
      .iter()
      .map(|rendered| rendered.text())
      .collect()
}

/// What the plugin writes after `user`'s name in the member list.
fn after_name(app: &App, user: User) -> Vec<String> {
   written(app, Decoration::NameOutsideDms, user.id())
}

/// What the plugin writes after `user`'s name in the DM list.
fn after_dm(app: &App, user: User) -> Vec<String> {
   written(app, Decoration::DmName, user.id())
}

/// Desktop Phoenix on Windows and Linux, the only clients whose message
/// headers plugins write.
fn writes_names(app: &App) -> bool {
   matches!(app.host(), Host::Windows | Host::Linux)
}

/// What `user`'s name becomes on a message they send in `channel`.
fn header(app: &App, channel: Channel, user: User) -> Vec<String> {
   written(app, Decoration::AuthorText, channel.says(user, "hello"))
}

/// What `user`'s name becomes in the preview of a reply to them.
fn preview(app: &App, channel: Channel, user: User) -> Vec<String> {
   channel.says(user, "hello");
   written(
      app,
      Decoration::ReplyAuthorText,
      channel.answers(app.user(), "hi"),
   )
}

/// Someone with a nickname in a server, and a channel there.
fn nicknamed(app: &App) -> (Server, Channel, User) {
   let server = app.server();
   let user = app.user();
   server.member(user).nickname("Nick");
   (server, server.channel(), user)
}

scenario!(writes_the_username_then_the_nickname, |app| {
   if !writes_names(app) {
      return;
   }
   let (_, channel, user) = nicknamed(app);
   let message = channel.says(user, "hello");

   assert_eq!(written(app, Decoration::AuthorText, message), [format!(
      "{} (Nick)",
      user.username()
   )]);
   let drawn = app.decorations(Decoration::AuthorText, message);
   let colors = drawn[0]
      .pieces
      .iter()
      .map(|piece| piece.color)
      .collect::<Vec<_>>();
   assert_eq!(colors, [None, Some(0xFF94_9BA4)]);
});

scenario!(writes_each_mode, |app| {
   if !writes_names(app) {
      return;
   }
   let (_, channel, user) = nicknamed(app);
   let name = user.username();

   app.setting("mode").pick("nick-user");
   assert_eq!(header(app, channel, user), [format!("Nick ({name})")]);
   app.setting("mode").pick("user");
   assert_eq!(header(app, channel, user), [name]);
   // Discord's own name already is the nickname.
   app.setting("mode").pick("nick");
   assert!(header(app, channel, user).is_empty());
});

scenario!(writes_a_name_equal_to_the_username_once, |app| {
   if !writes_names(app) {
      return;
   }
   let server = app.server();
   let channel = server.channel();
   let user = app.user();
   server
      .member(user)
      .nickname(&user.username().to_uppercase());
   assert!(header(app, channel, user).is_empty());

   app.setting("always").switch(true);

   assert_eq!(header(app, channel, user), [format!(
      "{} ({})",
      user.username(),
      user.username().to_uppercase()
   )]);
});

scenario!(writes_the_display_name_in_place_of_the_username, |app| {
   if !writes_names(app) {
      return;
   }
   let (_, channel, user) = nicknamed(app);
   user.display_name("Someone Else");

   app.setting("displayNames").switch(true);

   assert_eq!(header(app, channel, user), ["Someone Else (Nick)"]);
});

scenario!(prefers_friend_nicknames_where_set_to, |app| {
   if !writes_names(app) {
      return;
   }
   let (server, channel, user) = nicknamed(app);
   let unnicked = app.user();
   let _ = server.member(unnicked);
   for (friend, name) in [(user, "Pal"), (unnicked, "Buddy")] {
      friend.befriend();
      friend.friend_nickname(name);
   }
   let dm = app.dm_with(user);
   let name = user.username();
   let nick = |nick: &str| [format!("{name} ({nick})")];

   assert_eq!(header(app, dm, user), nick("Pal"));
   assert_eq!(header(app, channel, user), nick("Nick"));
   assert!(header(app, channel, unnicked).is_empty());

   app.setting("friendNicknames").pick("always");
   assert_eq!(header(app, dm, user), nick("Pal"));
   assert_eq!(header(app, channel, user), nick("Pal"));

   app.setting("friendNicknames").pick("fallback");
   assert_eq!(header(app, channel, user), nick("Nick"));
   assert_eq!(header(app, channel, unnicked), [format!(
      "{} (Buddy)",
      unnicked.username()
   )]);
});

scenario!(writes_reply_previews_only_when_set_to, |app| {
   if !writes_names(app) {
      return;
   }
   let (_, channel, user) = nicknamed(app);
   assert!(preview(app, channel, user).is_empty());

   app.setting("inReplies").switch(true);

   // The reply pings them, which Discord marks with an "@".
   assert_eq!(preview(app, channel, user), [format!(
      "@{} (Nick)",
      user.username()
   )]);
});

scenario!(writes_the_username_in_the_look_picked, |app| {
   if !writes_names(app) {
      return;
   }
   let (_, channel, user) = nicknamed(app);

   app.setting("usernameStyle").pick("at");
   app.setting("usernameColor").pick("custom");
   app.setting("customUsernameColor").text("#102030");
   app.setting("style").pick("dot");
   app.setting("color").pick("blurple");

   let drawn = app.decorations(Decoration::AuthorText, channel.says(user, "hello"));
   let pieces = drawn[0]
      .pieces
      .iter()
      .map(|piece| (piece.text.clone(), piece.color))
      .collect::<Vec<_>>();
   assert_eq!(pieces, [
      (format!("@{}", user.username()), Some(0xFF10_2030)),
      (" · Nick".to_owned(), Some(0xFF58_65F2)),
   ]);
});

scenario!(leaves_message_headers_alone_when_switched_off, |app| {
   let (_, channel, user) = nicknamed(app);

   app.setting("messageHeaders").switch(false);

   assert!(header(app, channel, user).is_empty());
});

scenario!(shows_the_username_of_someone_with_a_nickname, |app| {
   let user = app.user();
   app.server().member(user).nickname("Nick");
   app.setting("memberList").switch(true);

   assert_eq!(after_name(app, user), [format!("({})", user.username())]);
});

scenario!(shows_the_username_of_someone_with_a_display_name, |app| {
   let user = app.user();
   user.display_name("Someone Else");
   app.setting("memberList").switch(true);

   assert_eq!(after_name(app, user), [format!("({})", user.username())]);
});

scenario!(shows_a_matching_username_only_when_set_to, |app| {
   let user = app.user();
   user.display_name(&user.username().to_uppercase());
   app.setting("memberList").switch(true);
   assert!(after_name(app, user).is_empty());

   app.setting("always").switch(true);

   assert_eq!(after_name(app, user), [format!("({})", user.username())]);
});

scenario!(writes_the_username_in_the_style_picked, |app| {
   let user = app.user();
   user.display_name("Someone Else");
   app.setting("memberList").switch(true);

   app.setting("style").pick("at");

   assert_eq!(after_name(app, user), [format!("@{}", user.username())]);
});

scenario!(
   shows_in_the_member_list_by_default_only_where_messages_cannot,
   |app| {
      let user = app.user();
      user.display_name("Someone Else");
      assert_eq!(after_name(app, user).is_empty(), writes_names(app));

   app.setting("memberList").switch(false);

   assert!(after_name(app, user).is_empty());
});

scenario!(leaves_the_dm_list_alone_until_switched_on, |app| {
   let user = app.user();
   user.display_name("Someone Else");
   let _ = app.dm_with(user);
   assert!(after_dm(app, user).is_empty());

   app.setting("dmList").switch(true);

   assert_eq!(after_dm(app, user), [format!("({})", user.username())]);
});
