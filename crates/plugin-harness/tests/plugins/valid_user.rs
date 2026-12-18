use std::time::Duration;

use phoenix_runtime::Tweak;
use plugin_harness::{
   Api,
   App,
   Event,
   Host,
   Message,
   Read,
   Received,
   scenario,
};
use serde::{
   Deserialize,
   Serialize,
};

const WRITER: u64 = 100_000_000_000_000_001;
const STRANGER: u64 = 100_000_000_000_000_002;

/// Whether `app` tells of no hover on a mention, so the plugin looks people up
/// as their messages come.
fn hoverless(app: &App) -> bool {
   matches!(app.host(), Host::Android | Host::Ios | Host::Macos)
}

/// Longer than the plugin pauses after a request.
const PAUSE: Duration = Duration::from_millis(400);

/// What the client gets for a profile it can't read.
#[derive(Deserialize)]
struct Deduced {
   user:         Stranger,
   user_profile: About,
   badges:       Vec<Badge>,
}

#[derive(Deserialize)]
struct About {
   accent_color: u32,
   banner:       String,
}

#[derive(Deserialize)]
struct Badge {
   id: String,
}

fn user(user: u64) -> Api {
   Api::User { user }
}

/// A profile Discord's client opened, as far as its user goes.
#[derive(Deserialize, Serialize)]
struct Opened {
   user: Stranger,
}

#[derive(Deserialize, Serialize)]
struct Stranger {
   id:       String,
   username: String,
}

fn mentioning(app: &App, message: u64, users: &[u64]) -> Received {
   let content = users
      .iter()
      .map(|user| format!("<@{user}>"))
      .collect::<Vec<String>>()
      .join(" ");
   app.receive(
      Event::MessageCreate,
      &Message::new(message).saying(&content),
   )
   .expect("Discord takes the message")
}

scenario!(names_someone_who_wrote_earlier, |app| {
   if !hoverless(app) {
      return;
   }
   let earlier = Message::new(900).by(WRITER).saying("hi");
   app.receive(Event::MessageCreate, &earlier)
      .expect("Discord takes the message");

   assert_eq!(mentioning(app, 901, &[WRITER]).mentions(), [WRITER]);
   assert_eq!(app.requests(), []);
});

scenario!(fetches_someone_unknown_then_updates_the_message, |app| {
   if !hoverless(app) {
      return;
   }
   app.reply(Api::Profile { user: STRANGER }, 200);

   assert!(mentioning(app, 901, &[STRANGER]).mentions().is_empty());

   let edited = app.edited().expect("the plugin updates the message");
   assert_eq!(edited.mentions(), [STRANGER]);
   assert_eq!(mentioning(app, 902, &[STRANGER]).mentions(), [STRANGER]);
   assert_eq!(app.requests(), [Api::Profile { user: STRANGER }]);
});

scenario!(asks_once_for_someone_discord_does_not_know, |app| {
   if !hoverless(app) {
      return;
   }
   app.reply(Api::Profile { user: STRANGER }, 404);

   assert!(mentioning(app, 901, &[STRANGER]).mentions().is_empty());
   assert!(app.edited().is_none());
   assert!(mentioning(app, 902, &[STRANGER]).mentions().is_empty());
   assert_eq!(app.requests(), [Api::Profile { user: STRANGER }]);
});

scenario!(asks_for_nobody_in_a_message_that_mentions_many, |app| {
   let many = [STRANGER, STRANGER + 1, STRANGER + 2, STRANGER + 3];

   assert!(mentioning(app, 901, &many).mentions().is_empty());
   assert_eq!(app.requests(), []);
});

scenario!(names_someone_tagged_by_nickname, |app| {
   if !hoverless(app) {
      return;
   }
   let earlier = Message::new(900).by(WRITER).saying("hi");
   app.receive(Event::MessageCreate, &earlier)
      .expect("Discord takes the message");

   let tagged = Message::new(901).saying(&format!("<@!{WRITER}>"));
   let received = app
      .receive(Event::MessageCreate, &tagged)
      .expect("Discord takes the message");

   assert_eq!(received.mentions(), [WRITER]);
});

scenario!(names_someone_in_an_edited_message, |app| {
   if !hoverless(app) {
      return;
   }
   let earlier = Message::new(900).by(WRITER).saying("hi");
   app.receive(Event::MessageCreate, &earlier)
      .expect("Discord takes the message");

   let edit = Message::new(901).saying(&format!("<@{WRITER}>"));
   let received = app
      .receive(Event::MessageUpdate, &edit)
      .expect("Discord takes the edit");

   assert_eq!(received.mentions(), [WRITER]);
   assert_eq!(app.requests(), []);
});

scenario!(learns_someone_from_a_profile_discord_opened, |app| {
   if !hoverless(app) {
      return;
   }
   let opened = Opened {
      user: Stranger {
         id:       STRANGER.to_string(),
         username: "stranger".to_owned(),
      },
   };
   let _: Opened = app.reads(Read::Profile { user: STRANGER }, &opened);

   assert_eq!(mentioning(app, 901, &[STRANGER]).mentions(), [STRANGER]);
   assert_eq!(app.requests(), []);
});

scenario!(asks_for_each_of_three_strangers_in_a_message, |app| {
   if !hoverless(app) {
      return;
   }
   let three = [STRANGER, STRANGER + 1, STRANGER + 2];
   for user in three {
      app.reply(Api::Profile { user }, 200);
   }

   assert!(mentioning(app, 901, &three).mentions().is_empty());

   let edited = app.edited().expect("the plugin updates the message");
   assert_eq!(edited.mentions(), three);
   assert_eq!(app.requests(), three.map(|user| Api::Profile { user }));
});

scenario!(still_asks_for_a_stranger_first_seen_among_many, |app| {
   if !hoverless(app) {
      return;
   }
   app.reply(Api::Profile { user: STRANGER }, 200);
   let many = [STRANGER, STRANGER + 1, STRANGER + 2, STRANGER + 3];
   drop(mentioning(app, 901, &many));

   assert!(mentioning(app, 902, &[STRANGER]).mentions().is_empty());

   let edited = app.edited().expect("the plugin updates the message");
   assert_eq!(edited.mentions(), [STRANGER]);
   assert_eq!(app.requests(), [Api::Profile { user: STRANGER }]);
});

scenario!(makes_mentions_of_unloaded_people_clickable, |app| {
   assert_eq!(app.tweaks(), [Tweak::OpenUnloadedUsers]);
});

scenario!(asks_for_nobody_until_the_pointer_enters_a_mention, |app| {
   if hoverless(app) {
      return;
   }
   app.reply(user(STRANGER), 200);

   let received = mentioning(app, 901, &[STRANGER]);

   assert!(received.mentions().is_empty());
   assert_eq!(app.requests(), []);
   assert!(app.loaded().is_empty());

   app.hover_mentions(&[STRANGER]);

   assert_eq!(app.requests(), [user(STRANGER)]);
   assert_eq!(app.loaded(), [STRANGER]);
});

scenario!(asks_for_nobody_in_an_embed_until_a_hover, |app| {
   if hoverless(app) {
      return;
   }
   app.reply(user(STRANGER), 200);
   let bot = Message::new(901).embedded_by_bot(WRITER, &format!("banned <@{STRANGER}>"));
   app.receive(Event::MessageCreate, &bot)
      .expect("Discord takes the message");

   assert_eq!(app.requests(), []);

   app.hover_mentions(&[STRANGER]);

   assert_eq!(app.loaded(), [STRANGER]);
});

scenario!(asks_once_for_someone_the_pointer_comes_back_to, |app| {
   if hoverless(app) {
      return;
   }
   app.reply(user(STRANGER), 200);

   app.hover_mentions(&[STRANGER, STRANGER, STRANGER]);
   let mut loaded = Vec::new();
   app.elapse_until(|app| {
      loaded.extend(app.loaded());
      loaded.len() >= 3
   });

   assert_eq!(app.requests(), [user(STRANGER)]);
   assert_eq!(loaded, [STRANGER; 3]);
});

scenario!(loads_someone_from_a_profile_discord_opened, |app| {
   if hoverless(app) {
      return;
   }
   let opened = Opened {
      user: Stranger {
         id:       STRANGER.to_string(),
         username: "stranger".to_owned(),
      },
   };

   let _: Opened = app.reads(Read::Profile { user: STRANGER }, &opened);

   assert_eq!(app.requests(), []);
   assert_eq!(app.loaded(), [STRANGER]);
});

scenario!(loads_someone_discord_has_cached_with_no_request, |app| {
   if hoverless(app) {
      return;
   }
   let known = app.user().id();

   app.hover_mentions(&[known]);

   assert_eq!(app.requests(), []);
   assert_eq!(app.loaded(), [known]);
});

scenario!(looks_up_the_last_five_hovered_latest_first, |app| {
   if hoverless(app) {
      return;
   }
   let seven = [0, 1, 2, 3, 4, 5, 6].map(|nth| STRANGER + nth);
   for one in seven {
      app.reply(user(one), 200);
   }

   app.hover_mentions(&seven);
   app.elapse_until(|app| app.requests().len() == 6);
   app.elapse(PAUSE);

   // The first is under way before the second comes, which the seventh then
   // takes the place of.
   assert_eq!(
      app.requests(),
      [0, 6, 5, 4, 3, 2].map(|nth| user(STRANGER + nth))
   );
});

scenario!(asks_again_once_a_rate_limit_ends, |app| {
   if hoverless(app) {
      return;
   }
   app.reply_once(user(STRANGER), 429);
   app.reply(user(STRANGER), 200);

   app.hover_mentions(&[STRANGER]);

   assert_eq!(app.requests(), [user(STRANGER)]);

   // A second without `retry_after`, then the pause.
   app.elapse_until(|app| app.requests().len() == 2);

   assert_eq!(app.requests(), [user(STRANGER), user(STRANGER)]);
   assert_eq!(app.loaded(), [STRANGER]);
});

scenario!(leaves_a_mention_of_someone_discord_does_not_know, |app| {
   if hoverless(app) {
      return;
   }
   app.reply(user(STRANGER), 404);

   app.hover_mentions(&[STRANGER]);

   assert_eq!(app.requests(), [user(STRANGER)]);
   assert!(app.loaded().is_empty());

   app.elapse(PAUSE);
   app.hover_mentions(&[STRANGER]);

   assert_eq!(app.requests(), [user(STRANGER), user(STRANGER)]);
});

scenario!(reads_the_profile_of_someone_discord_refuses_alone, |app| {
   if hoverless(app) {
      return;
   }
   app.reply(user(STRANGER), 403);
   app.reply(Api::Profile { user: STRANGER }, 200);

   app.hover_mentions(&[STRANGER]);

   assert_eq!(app.requests(), [user(STRANGER), Api::Profile {
      user: STRANGER,
   }]);
   assert_eq!(app.loaded(), [STRANGER]);
});

scenario!(answers_a_refused_profile_with_the_user, |app| {
   if hoverless(app) {
      return;
   }
   let opened = Read::Profile { user: STRANGER };
   assert!(app.refused::<Deduced>(opened, 403).is_none());
   app.reply(user(STRANGER), 200);
   app.hover_mentions(&[STRANGER]);

   let profile = app
      .refused::<Deduced>(Read::Profile { user: STRANGER }, 403)
      .expect("the plugin answers for Discord");

   assert_eq!(profile.user.id, STRANGER.to_string());
   assert_eq!(profile.user_profile.accent_color, 0x00FF_0000);
   assert_eq!(profile.user_profile.banner, "banner");
   // A banner tells of Nitro.
   let badges = profile.badges.iter().map(|badge| &badge.id[..]);
   assert_eq!(badges.collect::<Vec<&str>>(), [
      "active_developer",
      "premium"
   ]);
});
