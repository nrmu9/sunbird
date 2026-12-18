//! The profile of someone whose own can't be read, like anyone who shares no
//! server with the account: what their user alone tells.

use crate::{
   ToJson as _,
   sunbird::plugin::json::Value,
};

#[derive(sunbird_sdk::ToJson)]
struct Profile {
   user_profile:       About,
   badges:             Vec<Badge>,
   guild_badges:       Vec<Badge>,
   connected_accounts: Vec<Badge>,
   premium_type:       Option<u64>,
   premium_since:      Option<String>,
}

#[derive(sunbird_sdk::ToJson)]
struct About {
   bio:          String,
   pronouns:     String,
   accent_color: Option<u64>,
   banner:       Option<String>,
}

#[derive(sunbird_sdk::ToJson)]
struct Badge {
   id:          String,
   description: String,
   icon:        String,
   #[json(skip_if_none)]
   link:        Option<String>,
}

/// A public flag's bit, then its badge: id, description, icon and link, empty
/// where Discord has none.
type Flag = (u64, &'static str, &'static str, &'static str, &'static str);

const HYPESQUAD: &str = "https://discord.com/settings/hypesquad-online";
const BUGS: &str = "https://support.discord.com/hc/en-us/articles/360046057772-Discord-Bugs";
const PREMIUM: &str = "https://discord.com/settings/premium";

const FLAGS: [Flag; 12] = [
   (
      0,
      "staff",
      "Discord Staff",
      "5e74e9b61934fc1f67c65515d1f7e60d",
      "https://discord.com/company",
   ),
   (
      1,
      "partner",
      "Partnered Server Owner",
      "3f9748e53446a137a052f3454e2de41e",
      "https://discord.com/partners",
   ),
   (
      2,
      "hypesquad",
      "HypeSquad Events",
      "bf01d1073931f921909045f3a39fd264",
      "https://discord.com/hypesquad",
   ),
   (
      3,
      "bug_hunter_level_1",
      "Discord Bug Hunter",
      "2717692c7dca7289b35297368a940dd0",
      BUGS,
   ),
   (
      6,
      "hypesquad_house_1",
      "HypeSquad Bravery",
      "8a88d63823d8a71cd5e390baa45efa02",
      HYPESQUAD,
   ),
   (
      7,
      "hypesquad_house_2",
      "HypeSquad Brilliance",
      "011940fd013da3f7fb926e4a1cd2e618",
      HYPESQUAD,
   ),
   (
      8,
      "hypesquad_house_3",
      "HypeSquad Balance",
      "3aa41de486fa12454c3761e8e223442e",
      HYPESQUAD,
   ),
   (
      9,
      "early_supporter",
      "Early Supporter",
      "7060786766c9c840eb3019e725d2b358",
      PREMIUM,
   ),
   (
      14,
      "bug_hunter_level_2",
      "Discord Bug Hunter",
      "848f79194d4be5ff5f81505cbd0ce1e6",
      BUGS,
   ),
   (
      17,
      "verified_developer",
      "Early Verified Bot Developer",
      "6df5892e0f35b051f8b61eace34f4967",
      "",
   ),
   (
      18,
      "certified_moderator",
      "Moderator Programs Alumni",
      "fee1624003e2fee35cb398e125dc479b",
      "https://discord.com/safety",
   ),
   (
      22,
      "active_developer",
      "Active Developer",
      "6bdc42827a38498929a4920da12695d9",
      "https://support-dev.discord.com/hc/en-us/articles/10113997751447",
   ),
];

/// A profile holding `user`, as `GET /users/{id}` sent them, and the accent
/// color, banner and badges that tells of. Nitro is told by its type, or by a
/// banner or an animated avatar, which only subscribers and bots have.
pub fn deduced(user: &str) -> Option<String> {
   let user = Value::parse(user)?;
   let text = |key: &str| user.get(key).and_then(|value| value.text());
   let number = |key: &str| user.get(key).and_then(|value| value.unsigned());

   let flags = number("public_flags")
      .or_else(|| number("flags"))
      .unwrap_or(0);
   let banner = text("banner");
   let premium_type = number("premium_type");
   let bot = user
      .get("bot")
      .and_then(|bot| bot.boolean())
      .unwrap_or(false);
   let animated = text("avatar").is_some_and(|avatar| avatar.starts_with("a_"));
   let premium =
      premium_type.is_some_and(|kind| kind != 0) || !bot && (banner.is_some() || animated);

   let badges = FLAGS
      .iter()
      .filter(|(bit, ..)| flags >> bit & 1 == 1)
      .map(|&(_, id, description, icon, link)| (id, description, icon, link))
      .chain(premium.then_some((
         "premium",
         "Subscriber",
         "2ba85e8026a8614b640c2837bcdfe21b",
         PREMIUM,
      )))
      .map(|(id, description, icon, link)| {
         Badge {
            id:          id.to_owned(),
            description: description.to_owned(),
            icon:        icon.to_owned(),
            link:        (!link.is_empty()).then(|| link.to_owned()),
         }
      })
      .collect();
   let profile = Profile {
      user_profile: About {
         bio: String::new(),
         pronouns: String::new(),
         accent_color: number("accent_color"),
         banner,
      },
      badges,
      guild_badges: Vec::new(),
      connected_accounts: Vec::new(),
      premium_type,
      premium_since: None,
   };
   let profile = Value::parse(&profile.to_json())?;
   profile
      .set("user", &user.to_text())
      .then(|| profile.to_text())
}
