use phoenix_runtime::{
   RoleColorPlace,
   Tweak,
};
use plugin_harness::{
   App,
   Host,
   scenario,
};

/// What the plugin holds while these settings are on. Discord for macOS is
/// tested on arm64, which has none of these colors.
fn held(app: &App, places: &[RoleColorPlace], messages: Option<u8>) -> Vec<Tweak> {
   if matches!(app.host(), Host::Macos) {
      return Vec::new();
   }
   let mut tweaks = places
      .iter()
      .map(|&place| Tweak::RoleColors(place))
      .chain(messages.map(Tweak::RoleColorMessages))
      .collect::<Vec<_>>();
   tweaks.sort_by_key(|tweak| format!("{tweak:?}"));
   tweaks
}

const PLACES: [RoleColorPlace; 6] = [
   RoleColorPlace::Mentions,
   RoleColorPlace::ComposerMentions,
   RoleColorPlace::MemberList,
   RoleColorPlace::VoiceUsers,
   RoleColorPlace::Reactors,
   RoleColorPlace::PollVoters,
];

scenario!(colors_every_place_but_message_text, |app| {
   assert_eq!(app.tweaks(), held(app, &PLACES, None));
});

scenario!(turns_each_place_off_and_on_alone, |app| {
   for (setting, places) in [
      ("chatMentions", 0..2),
      ("memberList", 2..3),
      ("voiceUsers", 3..4),
      ("reactorsList", 4..5),
      ("pollResults", 5..6),
   ] {
      let others = [&PLACES[..places.start], &PLACES[places.end..]].concat();

      app.setting(setting).switch(false);
      assert_eq!(app.tweaks(), held(app, &others, None), "{setting}");

      app.setting(setting).switch(true);
      assert_eq!(app.tweaks(), held(app, &PLACES, None), "{setting}");
   }
});

scenario!(mixes_message_text_by_the_saturation, |app| {
   app.setting("colorChatMessages").switch(true);
   assert_eq!(app.tweaks(), held(app, &PLACES, Some(30)));

   app.setting("messageSaturation").number(75.4);
   assert_eq!(app.tweaks(), held(app, &PLACES, Some(75)));

   app.setting("messageSaturation").number(250.0);
   assert_eq!(app.tweaks(), held(app, &PLACES, Some(100)));

   app.setting("colorChatMessages").switch(false);
   assert_eq!(app.tweaks(), held(app, &PLACES, None));
});
