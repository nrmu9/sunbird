use plugin_harness::{
   App,
   Host,
   User,
   scenario,
};

/// Opens the dialog of a server with `friend`, whom the cache has in it.
fn open(app: &App, friend: User) -> plugin_harness::Server {
   let server = app.server();
   friend.befriend();
   server.member(friend);
   let _ = server.channel();
   app.press_server_action(server);
   server
}

scenario!(shows_the_server_under_its_own_header, |app| {
   open(app, app.user());

   let page = app.page();
   let texts = page.texts();
   assert_eq!(texts[0], "Server");
   for label in [
      "Server Owner",
      "Vanity Link",
      "Verification Level",
      "Server Boosts",
      "Roles",
   ] {
      assert!(texts.contains(&label), "{label} is missing from {texts:?}");
   }
   // Discord told neither, which Vencord shows differently.
   assert!(texts.contains(&"-") && texts.contains(&"?"));
   assert_eq!(page.tabs(), [
      "Server Info",
      "Friends",
      "Blocked Users",
      "Ignored Users"
   ]);
});

scenario!(counts_friends_once_their_tab_was_opened, |app| {
   let friend = app.user();
   friend.display_name("Close Friend");
   open(app, friend);
   app.page().pick(0, "1");

   let page = app.page();
   assert_eq!(page.tabs()[..3], [
      "Server Info",
      "Friends (1)",
      "Blocked Users"
   ]);
   assert_eq!(page.buttons(), ["Close Friend"]);
});

scenario!(opens_discords_menu_on_a_friend, |app| {
   let friend = app.user();
   let server = open(app, friend);
   app.page().pick(0, "1");

   let page = app.page();
   assert_eq!(page.buttons().len(), 1);
   let menus = if matches!(app.host(), Host::Macos) {
      vec![]
   } else {
      vec![(friend, Some(server))]
   };
   assert_eq!(page.user_menus(), menus);
});

scenario!(asks_discord_who_else_is_in_the_server, |app| {
   let unseen = app.user();
   unseen.display_name("Unseen Friend");
   unseen.befriend();
   let server = open(app, app.user());
   server.member_unseen(unseen);
   app.page().pick(0, "1");
   assert_eq!(app.page().tabs()[1], "Friends (1)");
   assert_eq!(app.members_asked(), [(server, vec![unseen])]);

   app.members_found(server, &[unseen]);
   assert_eq!(app.page().tabs()[1], "Friends (2)");
   assert!(app.page().buttons().contains(&"Unseen Friend"));

   // Once for each time the dialog opens.
   app.page().pick(0, "0");
   app.page().pick(0, "1");
   assert_eq!(app.members_asked(), [(server, vec![unseen])]);
});

scenario!(shows_an_empty_list_as_vencord_does, |app| {
   open(app, app.user());
   app.page().pick(0, "3");

   let page = app.page();
   assert_eq!(page.tabs()[3], "Ignored Users (0)");
   assert_eq!(page.buttons(), Vec::<&str>::new());
});
