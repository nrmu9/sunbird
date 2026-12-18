use std::cell::{
   Cell,
   RefCell,
};

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use sunbird::plugin::{
   entities::Message,
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::running_on,
   http::{
      Method as HttpMethod,
      Request as HttpRequest,
      fetch,
   },
   log::{
      Level,
      write,
   },
   messages::{
      SendHook,
      hook_send_later,
   },
   settings::{
      self,
      Value,
   },
   storage,
   types::{
      Icon,
      Place,
      Platform,
   },
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Checkbox,
      Choice as UiChoice,
      Component,
      Decorator,
      Dialog,
      DialogSize,
      MenuSide,
      MessageAction,
      Mounted,
      Node,
      Note,
      NoteLink,
      NoteRun,
      Piece,
      Rendered,
      Select,
      SelectEntry,
      Space,
      Stack,
      Text,
      TextStyle,
      Toggle,
      UiError,
      add_message_action,
      add_message_button,
      add_message_note,
      decorate,
      keys_held,
      mount,
      open_dialog,
      show_tooltip,
      toast,
   },
};
use sunbird_sdk::{
   Decoration,
   Event,
   MenuRow,
   Slot,
};

#[derive(Clone, Copy, PartialEq, sunbird_sdk::Choice)]
enum Service {
   #[choice(value = "google", label = "Google Translate")]
   Google,
   #[choice(value = "deepl", label = "DeepL Free (API key required)")]
   Deepl,
   #[choice(value = "deepl-pro", label = "DeepL Pro (API key required)")]
   DeeplPro,
   #[choice(value = "kagi", label = "Kagi, standard quality")]
   Kagi,
   #[choice(
      value = "kagi-best",
      label = "Kagi, best quality (about 10x the usage)"
   )]
   KagiBest,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "customize",
      title = "Customize translation languages & Auto-Translate",
      description = "Pick the languages from a list"
   )]
   customize:       (),
   #[setting(
      key = "receivedInput",
      title = "Received input",
      description = "Language incoming messages are translated from, as a code like de, or auto",
      default = "auto"
   )]
   received_input:  String,
   // Named before the others, and kept so nobody's choice is lost.
   #[setting(
      key = "target",
      title = "Received output",
      description = "Language incoming messages are translated to, as a code like en or de",
      default = "en"
   )]
   received_output: String,
   #[setting(
      key = "sentInput",
      title = "Sent input",
      description = "Language your messages are translated from, as a code like de, or auto",
      default = "auto"
   )]
   sent_input:      String,
   #[setting(
      key = "sentOutput",
      title = "Sent output",
      description = "Language your messages are translated to, as a code like en or de",
      default = "en"
   )]
   sent_output:     String,
   #[setting(
      key = "service",
      title = "Service",
      description = "Translation provider",
      default = Service::Google
   )]
   service:         Service,
   #[setting(
      key = "deeplApiKey",
      title = "DeepL API key",
      description = "Your DeepL API key (from deepl.com/your-account)",
      default = "",
      secret
   )]
   deepl_key:       String,
   #[setting(
      key = "kagiToken",
      title = "Kagi session token",
      description = "The token from the Session Link in kagi.com/settings/user_details",
      default = "",
      secret
   )]
   kagi_token:      String,
   #[setting(
      key = "autoTranslate",
      title = "Auto Translate",
      description = "Automatically translate your messages before sending. You can also \
                     Shift+click or right-click the translate button to toggle this. Desktop only",
      default = false
   )]
   auto_translate:  bool,
   #[setting(
      key = "showAutoTranslateTooltip",
      title = "Show Auto Translate tooltip",
      description = "Show a tooltip on the chat bar button when a message is auto-translated",
      default = true
   )]
   show_tooltip:    bool,
   #[setting(
      key = "chatBarButton",
      title = "Chat bar button",
      description = "Show the Translate button in the chat bar. Desktop only",
      default = true
   )]
   chat_bar_button: bool,
   #[setting(
      key = "channels",
      title = "Channels",
      description = "Channel IDs to translate, separated by commas",
      default = ""
   )]
   channels:        String,
}

impl Options {
   /// The languages a message goes from and to.
   fn languages(&self, side: Side) -> (&str, &str) {
      let (from, to) = match side {
         Side::Received => (&self.received_input, &self.received_output),
         Side::Sent => (&self.sent_input, &self.sent_output),
      };
      (or(from, AUTO), or(to, "en"))
   }
}

#[derive(Clone, Copy)]
enum Side {
   Received,
   Sent,
}

/// `code`, or `default` for a box left empty.
fn or<'a>(code: &'a str, default: &'a str) -> &'a str {
   match code.trim() {
      "" => default,
      code => code,
   }
}

const AUTO: &str = "auto";
const GOOGLE_KEY: &str = "AIzaSyDLEeFI5OtFBwYBIoK_jj5m32rZK5CkCXA";
const MAX_NOTES: usize = 512;
/// How long the chat bar button's tooltip stays after a message it
/// translated, in milliseconds.
const TOOLTIP_MS: u32 = 2000;
/// Discord's `green-360`.
const GREEN: u32 = 0x23_A5_5A;
/// The storage key of the "Don't show this again" in the confirm dialog.
const ALERT_DISMISSED: &str = "dismissedAutoTranslateAlert";
const ICON: &str = "Language";

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Message,
   ChatButton,
   Dialog,
   ReceivedInput,
   ReceivedOutput,
   SentInput,
   SentOutput,
   AutoTranslate,
   DontShowAgain,
   Disable,
   GotIt,
}

#[derive(sunbird_sdk::FromJson)]
struct SupportedLanguages {
   #[json(rename = "sourceLanguages", default)]
   source_languages: Vec<SourceLanguage>,
}

#[derive(sunbird_sdk::FromJson)]
struct SourceLanguage {
   language: String,
   name:     String,
}

#[derive(sunbird_sdk::FromJson)]
struct GoogleResponse {
   translation:     String,
   #[json(rename = "sourceLanguage")]
   source_language: String,
}

#[derive(sunbird_sdk::FromJson)]
struct DeeplResponse {
   translations: Vec<DeeplTranslation>,
}

#[derive(sunbird_sdk::FromJson)]
struct DeeplTranslation {
   #[json(rename = "detected_source_language")]
   detected_source_language: String,
   text:                     String,
}

#[derive(sunbird_sdk::ToJson)]
struct DeeplBody {
   text:        Vec<String>,
   #[json(rename = "target_lang")]
   target_lang: String,
   #[json(rename = "source_lang", skip_if_none)]
   source_lang: Option<String>,
}

#[derive(sunbird_sdk::FromJson)]
struct KagiResponse {
   translation:       String,
   #[json(rename = "detected_language")]
   detected_language: Option<KagiLanguage>,
}

#[derive(sunbird_sdk::FromJson)]
struct KagiLanguage {
   iso:   String,
   label: String,
}

#[derive(sunbird_sdk::ToJson)]
struct KagiBody {
   text:            String,
   #[json(rename = "source_lang")]
   source_lang:     String,
   #[json(rename = "target_lang")]
   target_lang:     String,
   #[json(rename = "skip_definition")]
   skip_definition: bool,
   model:           String,
}

struct Translation {
   text:  String,
   from:  String,
   /// The name of `from`, where the service says it.
   label: Option<String>,
}

/// What is under a message.
#[derive(Clone)]
enum Shown {
   Translated {
      text: String,
      from: String,
   },
   /// A line of the plugin's own.
   Line(String),
}

/// The chat bar button and the mount that keeps it drawn.
struct ChatButton {
   node:     Node,
   _mounted: Mounted,
}

thread_local! {
   static NOTES: RefCell<Vec<(u64, Shown)>> = const { RefCell::new(Vec::new()) };
   static LANGUAGES: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
   static DECORATOR: RefCell<Option<Decorator>> = const { RefCell::new(None) };
   static HOOKS: RefCell<Option<Subscription>> = const { RefCell::new(None) };
   static ACTIONS: RefCell<Vec<Action>> = const { RefCell::new(Vec::new()) };
   static CHAT_BUTTON: RefCell<Option<ChatButton>> = const { RefCell::new(None) };
   /// Held only while messages are translated before they are sent.
   static SENDS: RefCell<Option<SendHook>> = const { RefCell::new(None) };
   static DIALOG: RefCell<Option<Mounted>> = const { RefCell::new(None) };
   static QUOTA_TOLD: Cell<bool> = const { Cell::new(false) };
}

fn base_language(code: &str) -> String {
   code.split('-').next().unwrap_or(code).to_ascii_lowercase()
}

/// A language of any service by Google's code, in lowercase.
fn google_code(code: &str) -> String {
   let code = code.to_ascii_lowercase().replace('_', "-");
   match code.as_str() {
      "nb" => "no".to_owned(),
      "zh-hans" => "zh-cn".to_owned(),
      "zh-hant" => "zh-tw".to_owned(),
      _ => code,
   }
}

/// Whether a text in `from` needs no translation into `to`. Chinese is one
/// language in two scripts, which a translation turns into each other.
fn same_language(from: &str, to: &str) -> bool {
   let (from, to) = (google_code(from), google_code(to));
   let base = base_language(&from);
   base == base_language(&to) && (base != "zh" || from == to)
}

/// Google's languages as code and English name, empty when it does not
/// answer.
async fn languages() -> Vec<(String, String)> {
   let known = LANGUAGES.with_borrow(Clone::clone);
   if !known.is_empty() {
      return known;
   }
   let response = fetch(HttpRequest {
      method:  HttpMethod::Get,
      url:     format!("https://translate-pa.googleapis.com/v1/supportedLanguages?client=gtx&display_language=en&key={GOOGLE_KEY}"),
      headers: vec![],
      body:    None,
   })
   .await;
   let Some(parsed) = response
      .ok()
      .and_then(|response| SupportedLanguages::parse(&String::from_utf8_lossy(&response.body)))
   else {
      return Vec::new();
   };
   let found = parsed
      .source_languages
      .into_iter()
      .filter(|entry| entry.language != AUTO)
      .map(|entry| (entry.language, entry.name))
      .collect::<Vec<_>>();
   LANGUAGES.set(found.clone());
   found
}

/// The name of a language by its code in any service's spelling.
async fn language_name(code: &str) -> String {
   let google = google_code(code);
   languages()
      .await
      .into_iter()
      .find(|(known, _)| known.eq_ignore_ascii_case(&google))
      .map_or_else(|| code.to_owned(), |(_, name)| name)
}

async fn google(text: &str, from: &str, to: &str) -> Result<Translation, String> {
   let query = [
      ("params.client", "gtx"),
      ("dataTypes", "TRANSLATION"),
      ("key", GOOGLE_KEY),
      ("query.sourceLanguage", from),
      ("query.targetLanguage", to),
      ("query.text", text),
   ]
   .iter()
   .map(|(name, value)| format!("{name}={}", url_encode(value)))
   .collect::<Vec<_>>()
   .join("&");
   let response = fetch(HttpRequest {
      method:  HttpMethod::Get,
      url:     format!("https://translate-pa.googleapis.com/v1/translate?{query}"),
      headers: vec![],
      body:    None,
   })
   .await?;
   if response.status != 200 {
      return Err(format!("Google answered {}", response.status));
   }
   let body = String::from_utf8_lossy(&response.body);
   let Some(parsed) = GoogleResponse::parse(&body) else {
      return Err("Google answered something that is not JSON".to_owned());
   };
   Ok(Translation {
      text:  parsed.translation,
      from:  parsed.source_language,
      label: None,
   })
}

/// A language the user picked by Google's code, as DeepL translates into it.
fn deepl_target(code: &str) -> String {
   let code = code.to_ascii_lowercase();
   match code.as_str() {
      "zh-cn" => "zh-hans",
      "zh-tw" => "zh-hant",
      "no" => "nb",
      "en" => "en-us",
      "pt" => "pt-br",
      code => code,
   }
   .to_owned()
}

async fn deepl(
   key: &str,
   pro: bool,
   text: &str,
   from: &str,
   to: &str,
) -> Result<Translation, String> {
   let body = DeeplBody {
      text:        vec![text.to_owned()],
      target_lang: deepl_target(to),
      // DeepL detects the language of a request that names none.
      source_lang: (from != AUTO).then(|| base_language(&deepl_target(from))),
   }
   .to_json();
   let host = if pro { "api" } else { "api-free" };
   let response = fetch(HttpRequest {
      method:  HttpMethod::Post,
      url:     format!("https://{host}.deepl.com/v2/translate"),
      headers: vec![
         ("Content-Type".to_owned(), "application/json".to_owned()),
         ("Authorization".to_owned(), format!("DeepL-Auth-Key {key}")),
      ],
      body:    Some(body.into_bytes()),
   })
   .await?;
   match response.status {
      200 => {},
      403 => return Err("Invalid DeepL API key or version".to_owned()),
      456 => {
         if !QUOTA_TOLD.replace(true) {
            toast("DeepL API quota exceeded. Falling back to Google Translate");
         }
         return google(text, from, to).await;
      },
      status => return Err(format!("DeepL answered {status}")),
   }
   let translation = DeeplResponse::parse(&String::from_utf8_lossy(&response.body))
      .and_then(|parsed| parsed.translations.into_iter().next())
      .ok_or("DeepL answered something that is not a translation")?;
   Ok(Translation {
      text:  translation.text,
      from:  translation.detected_source_language,
      label: None,
   })
}

async fn kagi(
   token: &str,
   best: bool,
   text: &str,
   from: &str,
   to: &str,
) -> Result<Translation, String> {
   // Kagi writes `zh_cn` for Google's `zh-CN`.
   let kagi_code = |code: &str| code.to_ascii_lowercase().replace('-', "_");
   let body = KagiBody {
      text:            text.to_owned(),
      source_lang:     kagi_code(from),
      target_lang:     kagi_code(to),
      skip_definition: true,
      model:           if best {
         "best".to_owned()
      } else {
         "standard".to_owned()
      },
   }
   .to_json();
   let response = fetch(HttpRequest {
      method:  HttpMethod::Post,
      url:     format!(
         "https://translate.kagi.com/api/translate?token={}",
         url_encode(token)
      ),
      headers: vec![("Content-Type".to_owned(), "application/json".to_owned())],
      body:    Some(body.into_bytes()),
   })
   .await?;
   match response.status {
      200 => {},
      429 => {
         write(Level::Warn, "Kagi quota exceeded, using Google");
         return google(text, from, to).await;
      },
      401 | 403 => return Err("Kagi rejected the session token".to_owned()),
      status => {
         let text = String::from_utf8_lossy(&response.body).into_owned();
         return Err(format!("Kagi answered {status}: {text}"));
      },
   }
   let body = String::from_utf8_lossy(&response.body);
   let Some(parsed) = KagiResponse::parse(&body) else {
      return Err("Kagi answered something that is not JSON".to_owned());
   };
   let (from, label) = parsed
      .detected_language
      .map(|lang| (lang.iso, Some(lang.label)))
      .unwrap_or_default();
   Ok(Translation {
      text: parsed.translation,
      from,
      label,
   })
}

async fn translate(text: &str, side: Side, options: &Options) -> Result<Translation, String> {
   let (from, to) = options.languages(side);
   let kagi_token = options.kagi_token.trim();
   let deepl_key = options.deepl_key.trim();
   match options.service {
      Service::Google => google(text, from, to).await,
      Service::Deepl | Service::DeeplPro => {
         if deepl_key.is_empty() {
            toast("DeepL API key is not set. Resetting to Google");
            settings::set("service", &Value::Text("google".to_owned()));
            google(text, from, to).await
         } else {
            let pro = options.service == Service::DeeplPro;
            deepl(deepl_key, pro, text, from, to).await
         }
      },
      Service::Kagi | Service::KagiBest => {
         if kagi_token.is_empty() {
            write(
               Level::Warn,
               "Kagi is selected without a session token, using Google",
            );
            google(text, from, to).await
         } else {
            let best = options.service == Service::KagiBest;
            kagi(kagi_token, best, text, from, to).await
         }
      },
   }
}

fn url_encode(value: &str) -> String {
   let mut out = String::with_capacity(value.len());
   for byte in value.as_bytes() {
      match *byte {
         b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
            out.push(*byte as char)
         },
         _ => out.push_str(&format!("%{byte:02X}")),
      }
   }
   out
}

/// What there is to translate in `message`: its text, else a forwarded
/// message's, else what AutoMod quotes.
fn content(message: &Message) -> Option<String> {
   let filled = |text: &String| !text.trim().is_empty();
   message
      .content()
      .filter(filled)
      .or_else(|| message.snapshots().first()?.content().filter(filled))
      .or_else(|| {
         let at = message
            .embeds()
            .iter()
            .position(|embed| embed.kind().as_deref() == Some("auto_moderation_message"))?;
         let embed = message.json().get("embeds")?.items().into_iter().nth(at)?;
         embed.get("description")?.text().filter(filled)
      })
}

/// Puts `shown` under message `id`, or takes what is there away.
fn show_under(id: u64, shown: Option<Shown>) {
   let oldest = NOTES.with_borrow_mut(|notes| {
      notes.retain(|(key, _)| *key != id);
      notes.extend(shown.map(|shown| (id, shown)));
      (notes.len() > MAX_NOTES).then(|| notes.remove(0).0)
   });
   DECORATOR.with_borrow(|slot| {
      if let Some(decorator) = slot.as_ref() {
         for id in oldest.into_iter().chain([id]) {
            decorator.invalidate(Some(id));
         }
      }
   });
}

fn shown_under(id: u64) -> Option<Shown> {
   NOTES.with_borrow(|notes| {
      notes
         .iter()
         .find(|(key, _)| *key == id)
         .map(|(_, shown)| shown.clone())
   })
}

async fn translate_message(id: u64, content: &str, quiet: bool) {
   let content = content.trim();
   let options = Options::load();
   let (_, to) = options.languages(Side::Received);
   let translation = match translate(content, Side::Received, &options).await {
      Ok(translation) => translation,
      Err(err) if quiet => {
         write(Level::Warn, &format!("translating {id}: {err}"));
         return;
      },
      Err(err) => {
         toast(&format!("Translation failed: {err}"));
         return;
      },
   };
   if same_language(&translation.from, to) || translation.text.trim() == content {
      if !quiet {
         let name = language_name(to).await;
         show_under(id, Some(Shown::Line(format!("Already in {name}"))));
      }
      return;
   }
   let from = match translation.label {
      Some(label) => label,
      None => language_name(&translation.from).await,
   };
   show_under(
      id,
      Some(Shown::Translated {
         text: translation.text,
         from,
      }),
   );
}

fn chat_button(auto: bool) -> Component {
   Component::Button(Button {
      label:    "Open Translate Modal".to_owned(),
      icon:     Some(Icon::Mana(ICON.to_owned())),
      style:    ButtonStyle::Icon,
      active:   auto,
      disabled: false,
   })
}

fn on_desktop() -> bool {
   matches!(
      running_on(),
      Platform::Windows | Platform::Linux | Platform::Macos
   )
}

/// Follows the settings: the chat bar button, its color, and whether messages
/// wait for a translation before they are sent.
fn apply(options: &Options) {
   if !on_desktop() {
      return;
   }
   if !options.auto_translate {
      SENDS.set(None);
   } else if SENDS.with_borrow(Option::is_none) {
      match hook_send_later(Hook::Message.into()) {
         Ok(hook) => SENDS.set(Some(hook)),
         Err(err) => write(Level::Warn, &format!("no auto translate: {}", err.name())),
      }
   }
   if !options.chat_bar_button {
      CHAT_BUTTON.set(None);
   } else if CHAT_BUTTON.with_borrow(Option::is_none) {
      match mount_chat_button(options.auto_translate) {
         Ok(button) => CHAT_BUTTON.set(Some(button)),
         Err(err) => write(Level::Info, &format!("no chat bar button: {}", err.name())),
      }
   } else {
      CHAT_BUTTON.with_borrow(|button| {
         if let Some(button) = button {
            let _ = button.node.update(&chat_button(options.auto_translate));
         }
      });
   }
}

fn mount_chat_button(auto: bool) -> Result<ChatButton, UiError> {
   let node = Node::create(Hook::ChatButton.into(), &chat_button(auto))?;
   node.set_active_color(Some(GREEN))?;
   let mounted = mount(Slot::ComposerActions.name(), &node)?;
   Ok(ChatButton {
      node,
      _mounted: mounted,
   })
}

fn set_auto_translate(on: bool) {
   settings::set("autoTranslate", &Value::Switch(on));
}

/// Shift and the right button toggle without opening the dialog.
fn toggle_auto_translate() {
   let on = !Options::load().auto_translate;
   set_auto_translate(on);
   if on && storage::get(ALERT_DISMISSED).as_deref() != Some("true") {
      open(confirm());
   }
}

/// Shows a dialog in place of the one that is open.
fn open(dialog: Result<Mounted, UiError>) {
   match dialog {
      Ok(dialog) => DIALOG.set(Some(dialog)),
      Err(err) => write(Level::Warn, &format!("no dialog: {}", err.name())),
   }
}

fn stack(gap: Space) -> Stack {
   Stack {
      gap,
      align: Align::Stretch,
      wrap: false,
   }
}

fn line(value: &str, style: TextStyle) -> Result<Node, UiError> {
   Node::create(
      Hook::Dialog.into(),
      &Component::Text(Text {
         value: value.to_owned(),
         style,
         color: None,
      }),
   )
}

fn confirm() -> Result<Mounted, UiError> {
   let root = Node::create(Hook::Dialog.into(), &Component::Column(stack(Space::Md)))?;
   root.insert(
      &line(
         "You just enabled Auto Translate! Any message will automatically be translated before \
          being sent.",
         TextStyle::Body,
      )?,
      None,
   );
   let again = Node::create_checkbox(Hook::DontShowAgain.into(), &Checkbox {
      label:   "Don't show this again".to_owned(),
      checked: false,
   })?;
   root.insert(&again, None);
   let footer = Node::create(Hook::Dialog.into(), &Component::Row(stack(Space::Sm)))?;
   for (tag, label, style) in [
      (Hook::GotIt, "Got it", ButtonStyle::Secondary),
      (
         Hook::Disable,
         "Disable Auto-Translate",
         ButtonStyle::Primary,
      ),
   ] {
      let button = Node::create(
         tag.into(),
         &Component::Button(Button {
            label: label.to_owned(),
            icon: None,
            style,
            active: false,
            disabled: false,
         }),
      )?;
      footer.insert(&button, None);
   }
   open_dialog(
      &Dialog {
         title:    "Auto-Translate Enabled".to_owned(),
         subtitle: None,
         size:     DialogSize::Small,
      },
      &root,
      Some(&footer),
   )
}

/// The dialog's dropdowns: the setting each changes and what it holds.
fn language_settings(options: &Options) -> [(Hook, &'static str, &str); 4] {
   let (received_input, received_output) = options.languages(Side::Received);
   let (sent_input, sent_output) = options.languages(Side::Sent);
   [
      (
         Hook::ReceivedInput,
         "Language incoming messages are translated from",
         received_input,
      ),
      (
         Hook::ReceivedOutput,
         "Language incoming messages are translated to",
         received_output,
      ),
      (
         Hook::SentInput,
         "Language your messages are translated from",
         sent_input,
      ),
      (
         Hook::SentOutput,
         "Language your messages are translated to",
         sent_output,
      ),
   ]
}

async fn open_modal() {
   let languages = languages().await;
   if languages.is_empty() {
      toast("Google did not answer with its languages. Try again later");
      return;
   }
   open(modal(&languages));
}

fn modal(languages: &[(String, String)]) -> Result<Mounted, UiError> {
   let options = Options::load();
   let root = Node::create(Hook::Dialog.into(), &Component::Column(stack(Space::Md)))?;
   for (tag, title, selected) in language_settings(&options) {
      let entry = |(value, label): &(String, String)| {
         SelectEntry {
            value: value.clone(),
            label: label.clone(),
         }
      };
      let mut entries = languages.iter().map(entry).collect::<Vec<_>>();
      if matches!(tag, Hook::ReceivedInput | Hook::SentInput) {
         entries.insert(0, entry(&(AUTO.to_owned(), "Detect language".to_owned())));
      }
      // A code typed on the settings page that Google has no name for.
      let selected = match entries
         .iter()
         .find(|entry| entry.value.eq_ignore_ascii_case(selected))
      {
         Some(entry) => entry.value.clone(),
         None => {
            entries.push(entry(&(selected.to_owned(), selected.to_owned())));
            selected.to_owned()
         },
      };
      let section = Node::create(Hook::Dialog.into(), &Component::Column(stack(Space::Sm)))?;
      section.insert(&line(title, TextStyle::Label)?, None);
      section.insert(
         &Node::create_select(tag.into(), &Select {
            entries,
            selected: Some(selected),
         })?,
         None,
      );
      root.insert(&section, None);
   }
   if on_desktop() {
      root.insert(
         &Node::create(Hook::Dialog.into(), &Component::Divider)?,
         None,
      );
      let toggle = Node::create(
         Hook::AutoTranslate.into(),
         &Component::Toggle(Toggle {
            label: "Auto Translate".to_owned(),
            on:    options.auto_translate,
         }),
      )?;
      root.insert(&toggle, None);
      root.insert(
         &line(
            "Automatically translate your messages before sending. You can also Shift+click or \
             right-click the translate button to toggle this",
            TextStyle::Muted,
         )?,
         None,
      );
   }
   open_dialog(
      &Dialog {
         title:    "Translate".to_owned(),
         subtitle: None,
         size:     DialogSize::Small,
      },
      &root,
      None,
   )
}

struct Translate;

#[sunbird_sdk::plugin(
   tags: Hook,
   settings: Options,
   grants: [gateway, http, messages],
   description: "Translates messages with Google Translate, DeepL or Kagi, from a button over each message, in selected channels, or before you send them",
   version: "0.4.0",
   min_sunbird: "2026.12.18.0650",
   author: "amaanq",
)]
impl Plugin for Translate {
   async fn init() -> Result<(), String> {
      let subscription = subscribe(Hook::Message.into(), Event::MessageCreate.name(), Filter {
         channel: None,
         guild:   None,
         author:  None,
      })?;
      // Phones draw no note, so the same lines go under the message as markup
      // there, with no link to dismiss them.
      let decorator = match add_message_note(Hook::Message.into(), 0) {
         Err(UiError::NotOnThisPlatform) => {
            decorate(
               Hook::Message.into(),
               Decoration::MessageContentMarkup.name(),
               0,
            )
         },
         note => note,
      }?;
      let action = MessageAction {
         row:         UiChoice {
            label:  "Translate".to_owned(),
            icon:   Some(Icon::Mana(ICON.to_owned())),
            danger: false,
         },
         priority:    0,
         conditional: true,
         children:    vec![],
      };
      let row = add_message_action(Hook::Message.into(), &action)?;
      // Phones have only the top of the menu to offer.
      let _ = row
         .place(MenuSide::After, MenuRow::CopyText.name())
         .or_else(|_| row.place(MenuSide::Before, MenuRow::First.name()));
      // Phones have no toolbar over a message.
      let button = add_message_button(Hook::Message.into(), &action).ok();
      DECORATOR.set(Some(decorator));
      HOOKS.set(Some(subscription));
      ACTIONS.set([Some(row), button].into_iter().flatten().collect());
      apply(&Options::load());
      Ok(())
   }

   async fn gateway_event(_tag: Hook, payload: &Payload) {
      let Some(message) = payload.message() else {
         return;
      };
      let (Some(id), Some(channel)) = (message.id(), message.channel()) else {
         return;
      };
      let enabled = Options::load()
         .channels
         .split(',')
         .filter_map(|part| part.trim().parse::<u64>().ok())
         .any(|id| id == channel);
      if !enabled {
         return;
      }
      if let Some(content) = content(&message) {
         translate_message(id, &content, true).await;
      }
   }

   fn action_visible(_tag: Hook, message: &Message) -> bool {
      content(message).is_some()
   }

   async fn message_action(_tag: Hook, _child: Option<u32>, message: &Message) {
      if let (Some(id), Some(content)) = (message.id(), content(message)) {
         translate_message(id, &content, false).await;
      }
   }

   fn render_note(_tag: Hook, id: u64) -> Option<Note> {
      let mut runs = vec![NoteRun::Icon(Icon::Mana(ICON.to_owned()))];
      match shown_under(id)? {
         Shown::Translated { text, from } => {
            runs.push(NoteRun::Markup(text));
            runs.push(NoteRun::Text(format!("\n(translated from {from} - ")));
         },
         Shown::Line(text) => runs.push(NoteRun::Text(format!("{text} ("))),
      }
      runs.push(NoteRun::Link(NoteLink {
         text: "Dismiss".to_owned(),
         id:   0,
      }));
      runs.push(NoteRun::Text(")".to_owned()));
      Some(Note { runs, italic: true })
   }

   async fn note_link_pressed(_tag: Hook, message: u64, _link: u32) {
      show_under(message, None);
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      let text = match shown_under(id)? {
         Shown::Translated { text, from } => format!("{text}\n(translated from {from})"),
         Shown::Line(text) => text,
      };
      Some(Rendered {
         pieces: vec![Piece {
            text,
            color: None,
            icons: vec![],
         }],
         tint:   None,
      })
   }

   async fn send_later(_tag: Hook, text: String, _place: Place) -> Option<String> {
      if text.trim().is_empty() {
         return None;
      }
      let options = Options::load();
      if options.show_tooltip {
         CHAT_BUTTON.with_borrow(|button| {
            if let Some(button) = button {
               let _ = show_tooltip(&button.node, "Auto Translate Enabled", TOOLTIP_MS);
            }
         });
      }
      match translate(&text, Side::Sent, &options).await {
         Ok(translation) => Some(translation.text),
         Err(err) => {
            toast(&format!("Translation failed: {err}"));
            None
         },
      }
   }

   async fn ui_event(tag: Hook, event: UiEvent, _place: Place) {
      match (tag, event) {
         (Hook::ChatButton, UiEvent::Press) => {
            if keys_held().is_some_and(|keys| keys.shift) {
               toggle_auto_translate();
            } else {
               open_modal().await;
            }
         },
         (Hook::ReceivedInput, UiEvent::Input(code)) => save("receivedInput", code),
         (Hook::ReceivedOutput, UiEvent::Input(code)) => save("target", code),
         (Hook::SentInput, UiEvent::Input(code)) => save("sentInput", code),
         (Hook::SentOutput, UiEvent::Input(code)) => save("sentOutput", code),
         (Hook::AutoTranslate, UiEvent::Toggled(on)) => set_auto_translate(on),
         (Hook::DontShowAgain, UiEvent::Toggled(on)) => {
            let _ = storage::set(ALERT_DISMISSED, if on { "true" } else { "false" });
         },
         (Hook::Disable, UiEvent::Press) => {
            set_auto_translate(false);
            DIALOG.set(None);
         },
         (Hook::GotIt, UiEvent::Press) | (Hook::Dialog, UiEvent::Dismissed) => DIALOG.set(None),
         _ => {},
      }
   }

   async fn button_right_pressed(_tag: Hook, _place: Place) {
      toggle_auto_translate();
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      apply(&options);
   }

   async fn setting_pressed(_key: String) {
      open_modal().await;
   }
}

fn save(key: &str, code: String) {
   settings::set(key, &Value::Text(code));
}
