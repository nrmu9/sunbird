use std::cell::RefCell;

use sunbird::plugin::{
   log::{
      Level,
      write,
   },
   tweaks::{
      Held,
      take,
   },
};
use sunbird_sdk::{
   Tweak,
   role_color_messages,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "chatMentions",
      title = "Chat Mentions",
      description = "Show role colors in chat mentions (including in the message box)",
      default = true
   )]
   mentions:    bool,
   #[setting(
      key = "memberList",
      title = "Member List",
      description = "Show role colors in member list role headers",
      default = true
   )]
   member_list: bool,
   #[setting(
      key = "voiceUsers",
      title = "Voice Users",
      description = "Show role colors in the voice chat user list",
      default = true
   )]
   voice_users: bool,
   #[setting(
      key = "reactorsList",
      title = "Reactors List",
      description = "Show role colors in the reactors list",
      default = true
   )]
   reactors:    bool,
   #[setting(
      key = "pollResults",
      title = "Poll Results",
      description = "Show role colors in the poll results",
      default = true
   )]
   voters:      bool,
   #[setting(
      key = "colorChatMessages",
      title = "Color Chat Messages",
      description = "Color chat messages based on the author's role color",
      default = false
   )]
   messages:    bool,
   #[setting(
      key = "messageSaturation",
      title = "Message Saturation",
      description = "Intensity of message coloring.",
      default = 30.0,
      slider(
         min = 0.0,
         max = 100.0,
         step = 10.0,
         marks = [0.0, 10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 80.0, 90.0, 100.0]
      )
   )]
   saturation:  f64,
}

thread_local! {
   static HELD: RefCell<Vec<Held>> = const { RefCell::new(Vec::new()) };
}

impl Options {
   fn tweaks(&self) -> Vec<String> {
      let mut tweaks = [
         (self.mentions, Tweak::RoleColorMentions),
         (self.mentions, Tweak::RoleColorComposerMentions),
         (self.member_list, Tweak::RoleColorMemberList),
         (self.voice_users, Tweak::RoleColorVoiceUsers),
         (self.reactors, Tweak::RoleColorReactors),
         (self.voters, Tweak::RoleColorPollVoters),
      ]
      .into_iter()
      .filter(|&(on, _)| on)
      .map(|(_, tweak)| tweak.name().to_owned())
      .collect::<Vec<_>>();
      if self.messages {
         #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to 0..=100 first"
         )]
         let percent = self.saturation.round().clamp(0.0, 100.0) as u8;
         tweaks.push(role_color_messages(percent));
      }
      tweaks
   }

   /// Takes what is on before letting go of what was, so a place that stays
   /// on is not drawn without its color in between.
   fn apply(&self) {
      let held = self
         .tweaks()
         .iter()
         .filter_map(|tweak| {
            take(tweak)
               .inspect_err(|err| write(Level::Warn, &format!("{tweak}: {}", err.name())))
               .ok()
         })
         .collect();
      HELD.set(held);
   }
}

struct RoleColorEverywhere;

#[sunbird_sdk::plugin(
   platform: ["windows-x86_64", "linux-x86_64"],
   settings: Options,
   grants: [],
   description: "Adds the top role color anywhere possible",
   version: "1.0.0",
   min_sunbird: "2026.12.18.0650",
   author: "nrmu, port of Vencord \"RoleColorEverywhere\"",
)]
impl Plugin for RoleColorEverywhere {
   async fn init() -> Result<(), String> {
      Options::load().apply();
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      options.apply();
   }
}
