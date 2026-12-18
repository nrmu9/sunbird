use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use sunbird::plugin::{
   entities::Message,
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      defer,
      running_on,
      sleep,
   },
   log::{
      Level,
      write,
   },
   stores::{
      Cell,
      Rows,
      find_message,
      sql,
   },
   types::Platform,
   ui::{
      Decorator,
      Piece,
      Rendered,
      decorate,
   },
};
use sunbird_sdk::{
   Decoration,
   Event,
};

#[derive(Clone, Copy, Default, PartialEq, Eq, sunbird_sdk::Choice)]
enum Mode {
   #[default]
   #[choice(value = "user-nick", label = "Username then nickname")]
   UserNick,
   #[choice(value = "nick-user", label = "Nickname then username")]
   NickUser,
   #[choice(value = "user", label = "Username only")]
   User,
   #[choice(value = "nick", label = "Nickname only")]
   Nick,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, sunbird_sdk::Choice)]
enum FriendNicknames {
   #[default]
   #[choice(value = "dms", label = "Show friend nicknames only in direct messages")]
   Dms,
   #[choice(
      value = "always",
      label = "Prefer friend nicknames over server nicknames"
   )]
   Always,
   #[choice(
      value = "fallback",
      label = "Prefer server nicknames over friend nicknames"
   )]
   Fallback,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, sunbird_sdk::Choice)]
enum UsernameStyle {
   #[default]
   #[choice(value = "plain", label = "username")]
   Plain,
   #[choice(value = "at", label = "@username")]
   At,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum UsernameColor {
   #[choice(value = "name", label = "Automatic")]
   Name,
   #[choice(value = "muted", label = "Muted gray")]
   Muted,
   #[choice(value = "light", label = "Light gray")]
   Light,
   #[choice(value = "blurple", label = "Blurple")]
   Blurple,
   #[choice(value = "custom", label = "Custom")]
   Custom,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, sunbird_sdk::Choice)]
enum Style {
   #[choice(value = "plain", label = "name")]
   Plain,
   #[choice(value = "at", label = "@name")]
   At,
   #[default]
   #[choice(value = "parens", label = "(name)")]
   Parens,
   #[choice(value = "dot", label = "· name")]
   Dot,
}

impl Style {
   fn write(self, name: &str) -> String {
      match self {
         Self::Plain => name.to_owned(),
         Self::At => at(name),
         Self::Parens => format!("({name})"),
         Self::Dot => format!("· {name}"),
      }
   }
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Color {
   #[choice(value = "muted", label = "Muted gray")]
   Muted,
   #[choice(value = "light", label = "Light gray")]
   Light,
   #[choice(value = "blurple", label = "Blurple")]
   Blurple,
   #[choice(value = "custom", label = "Custom")]
   Custom,
}

/// Whether names can be written in messages. Elsewhere the member list is the
/// one place the plugin shows them by default: phones draw no text in message
/// headers, and Desktop Phoenix writes names there only on Windows and Linux.
fn writes_names() -> bool {
   matches!(running_on(), Platform::Windows | Platform::Linux)
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "mode",
      title = "Mode",
      description = "How to display usernames and nicks in messages",
      default = Mode::UserNick
   )]
   mode:                  Mode,
   #[setting(
      key = "friendNicknames",
      title = "Friend Nicknames",
      description = "How to prioritise friend nicknames over server nicknames",
      default = FriendNicknames::Dms
   )]
   friend_nicknames:      FriendNicknames,
   #[setting(
      key = "displayNames",
      title = "Display Names",
      description = "Use display names in place of usernames",
      default = false
   )]
   display_names:         bool,
   #[setting(
      key = "inReplies",
      title = "In Replies",
      description = "Also apply functionality to reply previews, on Windows and Linux",
      default = false
   )]
   in_replies:            bool,
   #[setting(
      key = "messageHeaders",
      title = "Show in message headers",
      description = "On Windows and Linux",
      default = true
   )]
   message_headers:       bool,
   #[setting(
      key = "memberList",
      title = "Show in the member list",
      description = "The username after each member's name, there and on profiles",
      default = !writes_names()
   )]
   member_list:           bool,
   #[setting(
      key = "dmList",
      title = "Show in the DM list",
      description = "The username after each name, where Discord shows only display names",
      default = false
   )]
   dm_list:               bool,
   #[setting(key = "usernameStyle", title = "Username style", default = UsernameStyle::Plain)]
   username_style:        UsernameStyle,
   #[setting(
      key = "usernameColor",
      title = "Username color",
      description = "Automatic gives it the role color when it comes first and the \
                     color of the second name when it comes second",
      default = UsernameColor::Name
   )]
   username_color:        UsernameColor,
   #[setting(
      key = "customUsernameColor",
      title = "Custom username color",
      description = "A hex color like #f0b232, used when Username color is Custom",
      default = "#f0b232"
   )]
   custom_username_color: String,
   #[setting(key = "style", title = "Style of the second name", default = Style::Parens)]
   style:                 Style,
   #[setting(key = "color", title = "Color of the second name", default = Color::Muted)]
   color:                 Color,
   #[setting(
      key = "customColor",
      title = "Custom color",
      description = "A hex color like #f0b232, used when Color of the second name is Custom",
      default = "#f0b232"
   )]
   custom_color:          String,
   #[setting(
      key = "always",
      title = "Show matching usernames",
      description = "Also when the name already is the username",
      default = false
   )]
   always:                bool,
}

// 0xAARRGGBB, from Discord's own text colors, which read on dark and light
// themes.
const MUTED: u32 = 0xFF94_9BA4;
const LIGHT: u32 = 0xFFDB_DEE1;
const BLURPLE: u32 = 0xFF58_65F2;

fn custom(hex: &str) -> u32 {
   let hex = hex.trim();
   let hex = hex.strip_prefix('#').unwrap_or(hex);
   u32::from_str_radix(hex, 16)
      .ok()
      .filter(|_| hex.len() == 6)
      .map_or(MUTED, |rgb| 0xFF00_0000 | rgb)
}

fn at(name: &str) -> String {
   if name.starts_with('@') {
      name.to_owned()
   } else {
      format!("@{name}")
   }
}

/// How names are written, from [`Options`].
struct Look {
   mode:             Mode,
   friend_nicknames: FriendNicknames,
   display_names:    bool,
   username_style:   UsernameStyle,
   username_color:   Option<u32>,
   style:            Style,
   color:            u32,
   always:           bool,
}

impl From<&Options> for Look {
   fn from(options: &Options) -> Self {
      Self {
         mode:             options.mode,
         friend_nicknames: options.friend_nicknames,
         display_names:    options.display_names,
         username_style:   options.username_style,
         username_color:   match options.username_color {
            UsernameColor::Name => None,
            UsernameColor::Muted => Some(MUTED),
            UsernameColor::Light => Some(LIGHT),
            UsernameColor::Blurple => Some(BLURPLE),
            UsernameColor::Custom => Some(custom(&options.custom_username_color)),
         },
         style:            options.style,
         color:            match options.color {
            Color::Muted => MUTED,
            Color::Light => LIGHT,
            Color::Blurple => BLURPLE,
            Color::Custom => custom(&options.custom_color),
         },
         always:           options.always,
      }
   }
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   MemberList,
   MessageHeaders,
   MemberUpdate,
   UserUpdate,
   DmList,
   Replies,
   FriendChange,
   FriendRemove,
}

impl Hook {
   /// The places names are written, each a decorator of its own.
   const PLACES: [(Self, Decoration); 4] = [
      (Self::MessageHeaders, Decoration::AuthorText),
      (Self::Replies, Decoration::ReplyAuthorText),
      (Self::MemberList, Decoration::NameOutsideDms),
      (Self::DmList, Decoration::DmName),
   ];
}

/// A person's account names.
struct Names {
   username: String,
   display:  Option<String>,
}

impl Names {
   fn handle(&self, display_names: bool) -> &str {
      match &self.display {
         Some(display) if display_names => display,
         _ => &self.username,
      }
   }
}

/// Who a message names.
struct Said {
   /// `None` in DMs.
   guild:  Option<u64>,
   /// `None` for webhooks, whose name is already all there is.
   author: Option<u64>,
   /// The author of the message it replies to, and whether it pings them.
   reply:  Option<(u64, bool)>,
}

#[derive(Default)]
struct State {
   hooks:    Vec<Subscription>,
   places:   Vec<(Hook, Decorator)>,
   look:     Option<Look>,
   names:    HashMap<u64, Names>,
   messages: HashMap<u64, Said>,
   /// Server nicknames by `(server, user)`.
   nicks:    HashMap<(u64, u64), Option<String>>,
   /// The names the account gave its friends, read once.
   friends:  Option<HashMap<u64, String>>,
   /// People with a server nickname anywhere, read once, since member keys are
   /// `guild:user` and a lookup by user would scan the whole table.
   nicked:   Option<HashSet<u64>>,
   loading:  HashSet<(Kind, u64)>,
}

/// What an id being looked up names.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
   Message,
   User,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

/// Phoenix stores people a moment after it first draws them.
const RETRIES_MS: [u32; 3] = [3000, 10_000, 30_000];
const MAX_KEPT: usize = 20_000;

fn keep<K: std::hash::Hash + Eq, V>(map: &mut HashMap<K, V>, key: K, value: V) {
   if map.len() >= MAX_KEPT {
      map.clear();
   }
   map.insert(key, value);
}

impl State {
   /// Draws every name again.
   fn invalidate(&self) {
      for (_, decorator) in &self.places {
         decorator.invalidate(None);
      }
   }

   /// Draws `user`'s name again, in the lists and on the messages known to
   /// name them.
   fn changed(&self, user: u64) {
      for (place, decorator) in &self.places {
         if matches!(place, Hook::MemberList | Hook::DmList) {
            decorator.invalidate(Some(user));
            continue;
         }
         for (&message, said) in &self.messages {
            let named = match place {
               Hook::Replies => said.reply.map(|(author, _)| author),
               _ => said.author,
            };
            if named == Some(user) {
               decorator.invalidate(Some(message));
            }
         }
      }
   }

   fn apply(&mut self, options: &Options) {
      let writes = writes_names();
      for (place, decoration) in Hook::PLACES {
         let on = match place {
            Hook::MessageHeaders => writes && options.message_headers,
            Hook::Replies => writes && options.in_replies,
            Hook::DmList => options.dm_list,
            _ => options.member_list,
         };
         if !on {
            self.places.retain(|(known, _)| *known != place);
         } else if self.places.iter().all(|(known, _)| *known != place) {
            // Below other decorators' 0, so the username sits right after the
            // name.
            match decorate(place.into(), decoration.name(), -1) {
               Ok(decorator) => self.places.push((place, decorator)),
               Err(err) => {
                  write(
                     Level::Warn,
                     &format!("{} names are off: {err:?}", decoration.name()),
                  )
               },
            }
         }
      }
      self.look = Some(options.into());
      self.invalidate();
   }

   /// The name `user` has in a message in `guild`, or in a DM without one, or
   /// `None` where Discord's own already is it.
   fn written(&self, user: u64, guild: Option<u64>, ping: bool) -> Option<Vec<Piece>> {
      let look = self.look.as_ref()?;
      let names = self.names.get(&user)?;
      let handle = names.handle(look.display_names);
      let server = guild.and_then(|guild| self.nicks.get(&(guild, user))?.as_deref());
      let friend = self
         .friends
         .as_ref()
         .and_then(|friends| friends.get(&user))
         .map(String::as_str);
      let own = names.handle(true);
      // Discord shows the name the account gave a friend in DMs alone.
      let shown = server
         .or_else(|| friend.filter(|_| guild.is_none()))
         .unwrap_or(own);
      let nick = match look.friend_nicknames {
         FriendNicknames::Always => friend.unwrap_or(shown),
         FriendNicknames::Dms => shown,
         FriendNicknames::Fallback => server.or(friend).unwrap_or(own),
      };
      let prefix = if ping { "@" } else { "" };
      let username = || {
         match look.username_style {
            UsernameStyle::Plain => handle.to_owned(),
            UsernameStyle::At => at(handle),
         }
      };
      let first = |name: &str, color| {
         let name = if ping {
            name.trim_start_matches('@')
         } else {
            name
         };
         Piece {
            text: format!("{prefix}{name}"),
            color,
            icons: Vec::new(),
         }
      };
      let second = |name: &str, color| {
         Piece {
            text:  format!(" {}", look.style.write(name)),
            color: Some(color),
            icons: Vec::new(),
         }
      };
      let same = handle.to_lowercase() == nick.to_lowercase() && !look.always;
      Some(match look.mode {
         Mode::User => vec![first(&username(), look.username_color)],
         Mode::UserNick if !same => {
            vec![
               first(&username(), look.username_color),
               second(nick, look.color),
            ]
         },
         Mode::NickUser if !same => {
            vec![
               first(nick, None),
               second(&username(), look.username_color.unwrap_or(look.color)),
            ]
         },
         _ if nick == shown => return None,
         _ => vec![first(nick, None)],
      })
   }

   /// The username after `user`'s name in a list, which may already show it.
   fn listed(&self, user: u64, dms: bool) -> Option<Vec<Piece>> {
      let look = self.look.as_ref()?;
      let names = self.names.get(&user)?;
      let handle = names.handle(look.display_names);
      let nicked = if dms {
         self
            .friends
            .as_ref()
            .is_some_and(|friends| friends.contains_key(&user))
      } else {
         self
            .nicked
            .as_ref()
            .is_some_and(|nicked| nicked.contains(&user))
      };
      if !nicked && names.handle(true).eq_ignore_ascii_case(handle) && !look.always {
         return None;
      }
      let name = match look.username_style {
         UsernameStyle::Plain => handle.to_owned(),
         UsernameStyle::At => at(handle),
      };
      Some(vec![Piece {
         text:  look.style.write(&name),
         color: Some(look.username_color.unwrap_or(look.color)),
         icons: Vec::new(),
      }])
   }
}

fn text(cell: &Cell) -> Option<String> {
   match cell {
      Cell::Text(text) => Some(text.clone()),
      Cell::Blob(bytes) => String::from_utf8(bytes.clone()).ok(),
      _ => None,
   }
}

fn column(rows: &Rows, row: usize, name: &str) -> Option<String> {
   let at = rows.columns.iter().position(|column| column == name)?;
   text(rows.rows.get(row)?.get(at)?)
}

/// `user`'s names as the cache holds them. Right after the first login the
/// store is not there yet, so a failed read counts as a user not stored yet.
async fn stored_names(user: u64) -> Option<Names> {
   let rows = sql(
      "SELECT json_extract(CAST(v AS TEXT), '$.username') AS username, \
       json_extract(CAST(v AS TEXT), '$.global_name') AS global_name \
       FROM users WHERE k = ? LIMIT 1"
         .to_owned(),
      vec![format!("{user:020}")],
   )
   .await
   .ok()?;
   Some(Names {
      username: column(&rows, 0, "username")?,
      display:  column(&rows, 0, "global_name"),
   })
}

/// `user`'s nickname in `guild`, or `None` for someone not stored there yet.
async fn stored_nick(guild: u64, user: u64) -> Option<Option<String>> {
   let rows = sql(
      "SELECT json_extract(CAST(v AS TEXT), '$.nick') AS nick FROM members WHERE k = ? LIMIT 1"
         .to_owned(),
      vec![format!("{guild:020}:{user:020}")],
   )
   .await
   .ok()?;
   (!rows.rows.is_empty()).then(|| column(&rows, 0, "nick"))
}

/// The server `channel` is in, which a stored message does not name.
async fn guild_of(channel: u64) -> Option<u64> {
   let rows = sql(
      "SELECT json_extract(CAST(v AS TEXT), '$.guild_id') AS guild FROM channels WHERE substr(k, \
       -20) = ? LIMIT 1"
         .to_owned(),
      vec![format!("{channel:020}")],
   )
   .await
   .ok()?;
   column(&rows, 0, "guild")?.parse().ok()
}

/// Reads who has a nickname and the names the account gave its friends, once.
async fn read_once() {
   let missing = STATE.with_borrow(|state| state.nicked.is_none() || state.friends.is_none());
   if !missing {
      return;
   }
   let nicked = sql(
      "SELECT DISTINCT substr(k, 22) AS user FROM members \
       WHERE json_extract(CAST(v AS TEXT), '$.nick') IS NOT NULL"
         .to_owned(),
      Vec::new(),
   )
   .await;
   let friends = sql(
      "SELECT json_extract(CAST(v AS TEXT), '$.id') AS user, json_extract(CAST(v AS TEXT), \
       '$.nickname') AS nickname FROM relationships WHERE json_extract(CAST(v AS TEXT), \
       '$.nickname') IS NOT NULL"
         .to_owned(),
      Vec::new(),
   )
   .await;
   let user = |rows: &Rows, row| column(rows, row, "user")?.parse::<u64>().ok();
   STATE.with_borrow_mut(|state| {
      match nicked {
         Ok(rows) => {
            let nicked = (0..rows.rows.len()).filter_map(|row| user(&rows, row));
            state.nicked.get_or_insert_default().extend(nicked);
         },
         Err(err) => write(Level::Warn, &format!("reading nicknames: {err}")),
      }
      match friends {
         Ok(rows) => {
            let known = state.friends.get_or_insert_default();
            for row in 0..rows.rows.len() {
               if let (Some(user), Some(name)) = (user(&rows, row), column(&rows, row, "nickname"))
               {
                  known.entry(user).or_insert(name);
               }
            }
         },
         Err(err) => write(Level::Warn, &format!("reading friends' names: {err}")),
      }
   });
}

/// Notes the names of `message`'s author, and returns who it is. An `older`
/// message, like one replied to, may hold names changed since.
fn author(message: &Message, older: bool) -> Option<u64> {
   let json = message.json();
   if json
      .get("webhook_id")
      .and_then(|id| id.unsigned())
      .is_some()
   {
      return None;
   }
   let author = json.get("author")?;
   let user = author.get("id")?.unsigned()?;
   let names = Names {
      username: author.get("username")?.text()?,
      display:  author.get("global_name").and_then(|name| name.text()),
   };
   STATE.with_borrow_mut(|state| {
      if !older || !state.names.contains_key(&user) {
         keep(&mut state.names, user, names);
      }
   });
   Some(user)
}

/// Whether `message` mentions `user`, as a reply that pings does.
fn mentions(message: &Message, user: u64) -> bool {
   message.json().get("mentions").is_some_and(|mentions| {
      mentions
         .items()
         .iter()
         .any(|mention| mention.get("id").and_then(|id| id.unsigned()) == Some(user))
   })
}

/// Looks up who `message` names, for [`State::written`].
async fn load_message(id: u64) -> Option<()> {
   read_once().await;
   let message = find_message(id).await?;
   let guild = match (message.guild(), message.channel()) {
      (None, Some(channel)) => guild_of(channel).await,
      (guild, _) => guild,
   };
   let replied = match (message.referenced(), message.reply_to()) {
      (None, Some(replied)) => find_message(replied).await,
      (replied, _) => replied,
   };
   // One read before comes back for a name forgotten since, and may hold an
   // older one than the rest were heard with.
   let again = STATE.with_borrow(|state| state.messages.contains_key(&id));
   let author = author(&message, again);
   let reply = replied
      .as_ref()
      .and_then(|replied| self::author(replied, true))
      .map(|user| (user, mentions(&message, user)));
   let people = [author, reply.map(|(user, _)| user)];
   let mut waiting = Vec::new();
   if let Some(guild) = guild {
      for user in people.into_iter().flatten() {
         if STATE.with_borrow(|state| state.nicks.contains_key(&(guild, user))) {
            continue;
         }
         match stored_nick(guild, user).await {
            Some(nick) => {
               STATE.with_borrow_mut(|state| keep(&mut state.nicks, (guild, user), nick));
            },
            None => waiting.push((guild, user)),
         }
      }
   }
   STATE.with_borrow_mut(|state| {
      keep(&mut state.messages, id, Said {
         guild,
         author,
         reply,
      });
      state.redraw_message(id);
   });
   for wait in RETRIES_MS {
      if waiting.is_empty() {
         break;
      }
      sleep(wait).await;
      let mut missing = Vec::new();
      for (guild, user) in waiting {
         if let Some(nick) = stored_nick(guild, user).await {
            STATE.with_borrow_mut(|state| {
               keep(&mut state.nicks, (guild, user), nick);
               state.changed(user);
            });
         } else {
            missing.push((guild, user));
         }
      }
      waiting = missing;
   }
   Some(())
}

impl State {
   fn redraw_message(&self, id: u64) {
      for (place, decorator) in &self.places {
         if matches!(place, Hook::MessageHeaders | Hook::Replies) {
            decorator.invalidate(Some(id));
         }
      }
   }
}

async fn load_user(user: u64) -> Option<()> {
   read_once().await;
   let mut found = stored_names(user).await;
   for wait in RETRIES_MS {
      if found.is_some() {
         break;
      }
      sleep(wait).await;
      found = stored_names(user).await;
   }
   let names = found?;
   STATE.with_borrow_mut(|state| {
      keep(&mut state.names, user, names);
      state.changed(user);
   });
   Some(())
}

struct ShowMeYourName;

#[sunbird_sdk::plugin(
   grants: [gateway],
   description: "Shows people's usernames and nicknames next to each other, or only one of them",
   version: "0.3.0",
   min_sunbird: "2026.12.18.0650",
   author: "vimjoyer",
   tags: Hook,
   settings: Options,
)]
impl Plugin for ShowMeYourName {
   async fn init() -> Result<(), String> {
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let mut hooks = Vec::new();
      for (hook, event) in [
         (Hook::MemberUpdate, Event::GuildMemberUpdate),
         (Hook::UserUpdate, Event::UserUpdate),
         (Hook::FriendChange, Event::RelationshipAdd),
         (Hook::FriendChange, Event::RelationshipUpdate),
         (Hook::FriendRemove, Event::RelationshipRemove),
      ] {
         match subscribe(hook.into(), event.name(), all) {
            Ok(subscription) => hooks.push(subscription),
            Err(err) => {
               write(
                  Level::Warn,
                  &format!("{} is not tracked: {err:?}", event.name()),
               )
            },
         }
      }
      let options = Options::load();
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.apply(&options);
      });
      Ok(())
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      let id = |key: &str| json.get(key).and_then(|id| id.unsigned());
      let name = |key: &str| json.get(key).and_then(|name| name.text());
      let user = match tag {
         Hook::MemberUpdate => {
            json
               .get("user")
               .and_then(|user| user.get("id"))
               .and_then(|id| id.unsigned())
         },
         _ => id("id"),
      };
      let Some(user) = user else {
         return;
      };
      STATE.with_borrow_mut(|state| {
         match tag {
            Hook::MemberUpdate => {
               let nick = name("nick");
               if nick.is_some()
                  && let Some(nicked) = &mut state.nicked
               {
                  nicked.insert(user);
               }
               if let Some(guild) = id("guild_id") {
                  keep(&mut state.nicks, (guild, user), nick);
               }
            },
            Hook::FriendChange | Hook::FriendRemove => {
               if let Some(friends) = &mut state.friends {
                  match name("nickname").filter(|_| tag == Hook::FriendChange) {
                     Some(nickname) => friends.insert(user, nickname),
                     None => friends.remove(&user),
                  };
               }
            },
            _ => {
               if let Some(username) = name("username") {
                  let display = name("global_name");
                  keep(&mut state.names, user, Names { username, display });
               }
            },
         }
         state.changed(user);
      });
   }

   fn render(tag: Hook, id: u64) -> Option<Rendered> {
      let pieces = STATE.with_borrow_mut(|state| {
         let (kind, known) = match tag {
            Hook::MemberList | Hook::DmList => (Kind::User, state.names.contains_key(&id)),
            // Names and messages are forgotten apart.
            _ => {
               let named = |user: u64| state.names.contains_key(&user);
               (
                  Kind::Message,
                  state.messages.get(&id).is_some_and(|said| {
                     said.author.is_none_or(named) && said.reply.is_none_or(|(user, _)| named(user))
                  }),
               )
            },
         };
         // Names a message brought do not say the lists' tables were read.
         let read = match tag {
            Hook::MemberList => state.nicked.is_some(),
            Hook::DmList => state.friends.is_some(),
            _ => true,
         };
         if !known || !read {
            if state.loading.insert((kind, id)) {
               defer(tag.into(), id);
            }
            return None;
         }
         if kind == Kind::User {
            return state.listed(id, tag == Hook::DmList);
         }
         let said = state.messages.get(&id)?;
         let (user, ping) = match tag {
            Hook::Replies => said.reply?,
            _ => (said.author?, false),
         };
         state.written(user, said.guild, ping)
      })?;
      Some(Rendered { pieces, tint: None })
   }

   async fn deferred(tag: Hook, id: u64) {
      let kind = match tag {
         Hook::MemberList | Hook::DmList => {
            load_user(id).await;
            Kind::User
         },
         _ => {
            load_message(id).await;
            Kind::Message
         },
      };
      STATE.with_borrow_mut(|state| state.loading.remove(&(kind, id)));
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      STATE.with_borrow_mut(|state| state.apply(&options));
   }
}
