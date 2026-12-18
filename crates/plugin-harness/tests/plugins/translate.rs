use phoenix_runtime::{
   Decoration,
   MenuSide,
   MountSlot,
};
use plugin_harness::{
   App,
   Event,
   HeldKeys,
   Host,
   Message,
   scenario,
};
use serde::Serialize;

const TRANSLATE: &str = "https://translate-pa.googleapis.com/v1/translate";
const LANGUAGES: &str = "https://translate-pa.googleapis.com/v1/supportedLanguages";
const KAGI: &str = "https://translate.kagi.com/api/translate";

/// Google's answer to a translation.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Translated {
   translation:     &'static str,
   source_language: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Languages {
   source_languages: [Language; 2],
}

#[derive(Serialize)]
struct Language {
   language: &'static str,
   name:     &'static str,
}

fn google(app: &App, translation: &'static str, source_language: &'static str) {
   app.web(TRANSLATE, 200, &Translated {
      translation,
      source_language,
   });
   app.web(LANGUAGES, 200, &Languages {
      source_languages: [
         Language {
            language: "es",
            name:     "Spanish",
         },
         Language {
            language: "en",
            name:     "English",
         },
      ],
   });
}

/// Kagi's answer to a translation.
#[derive(Serialize)]
struct KagiTranslated {
   translation:       &'static str,
   detected_language: Detected,
}

#[derive(Serialize)]
struct Detected {
   iso:   &'static str,
   label: &'static str,
}

fn kagi(app: &App, status: u16) {
   app.setting("service").pick("kagi");
   app.setting("kagiToken").text("synthetic-token");
   app.web(KAGI, status, &KagiTranslated {
      translation:       "hi there",
      detected_language: Detected {
         iso:   "es",
         label: "Español",
      },
   });
}

/// Where Discord itself draws a note with a link, which phones do not.
fn desktop(app: &App) -> bool {
   !matches!(app.host(), Host::Android | Host::Ios)
}

/// What is under message `message`. A phone's has no Dismiss.
fn under(app: &App, message: u64) -> Option<String> {
   if desktop(app) {
      return app.note(message).map(|note| note.text());
   }
   app.decorations(Decoration::MessageContentMarkup, message)
      .first()
      .map(|drawn| drawn.text())
}

/// How the plugin shows `text` translated from `from`.
fn translated(app: &App, text: &str, from: &str) -> Option<String> {
   let dismiss = if desktop(app) { " - Dismiss" } else { "" };
   Some(format!("{text}\n(translated from {from}{dismiss})"))
}

fn already_in(app: &App, language: &str) -> Option<String> {
   let dismiss = if desktop(app) { " (Dismiss)" } else { "" };
   Some(format!("Already in {language}{dismiss}"))
}

scenario!(shows_only_on_a_message_with_text, |app| {
   let mut buttons = vec![app.action()];
   if desktop(app) {
      buttons.push(app.message_button());
   }
   for button in buttons {
      assert_eq!(button.label(), "Translate");
      assert!(button.shown_on(&Message::new(900).saying("hola")));
      assert!(button.shown_on(&Message::new(901).forwarding("hola")));
      assert!(button.shown_on(&Message::new(902).automod("hola")));
      assert!(!button.shown_on(&Message::new(903)));
      assert!(!button.shown_on(&Message::new(904).saying(" ")));
      assert!(!button.shown_on(&Message::new(905).forwarding("")));
      assert!(!button.shown_on(&Message::new(906).embed()));
   }
});

scenario!(puts_the_menu_row_after_copy_text, |app| {
   let place = if desktop(app) {
      (MenuSide::After, "copy-text")
   } else {
      (MenuSide::Before, "first")
   };
   assert_eq!(app.action().place(), Some((place.0, place.1.to_owned())));
});

scenario!(translates_from_the_toolbar_until_dismissed, |app| {
   if !desktop(app) {
      return;
   }
   google(app, "hello", "es");
   let messages = [
      Message::new(900).saying("hola"),
      Message::new(901).forwarding("hola"),
      Message::new(902).automod("hola"),
   ];
   for message in &messages {
      app.message_button().press(message);
   }

   for id in 900..903 {
      let note = app.note(id).expect("the translation shows");
      assert_eq!(note.text(), "hello\n(translated from Spanish - Dismiss)");
      assert!(note.italic());
   }

   app.note(901)
      .expect("the translation shows")
      .click("Dismiss");
   assert!(app.note(901).is_none());
   assert!(app.note(900).is_some());
});

scenario!(draws_the_translation_under_the_message, |app| {
   google(app, "hello", "es");

   app.action().press(&Message::new(900).saying("hola"));

   assert_eq!(under(app, 900), translated(app, "hello", "Spanish"));
});

scenario!(says_when_the_message_is_in_the_target_language, |app| {
   google(app, "hello", "en");

   app.action().press(&Message::new(900).saying("hello"));

   assert_eq!(under(app, 900), already_in(app, "English"));
});

scenario!(says_when_google_fails, |app| {
   app.web(TRANSLATE, 500, &());

   app.action().press(&Message::new(900).saying("hola"));

   assert_eq!(app.toasts(), ["Translation failed: Google answered 500"]);
   assert_eq!(under(app, 900), None);
});

scenario!(says_already_in_a_regional_variant_of_the_target, |app| {
   google(app, "¡hola!", "es-419");
   app.setting("target").text("es");

   app.action().press(&Message::new(900).saying("hola"));

   assert_eq!(under(app, 900), already_in(app, "Spanish"));
});

scenario!(translates_new_messages_in_listed_channels, |app| {
   google(app, "hello", "es");
   app.setting("channels").text("5, 6");

   app.gateway(
      Event::MessageCreate,
      &Message::new(900).in_channel(6).saying("hola"),
   );
   app.gateway(
      Event::MessageCreate,
      &Message::new(901).in_channel(7).saying("hola"),
   );

   assert_eq!(under(app, 900), translated(app, "hello", "Spanish"));
   assert_eq!(under(app, 901), None);
});

scenario!(stays_quiet_when_a_listed_channel_fails, |app| {
   app.web(TRANSLATE, 500, &());
   app.setting("channels").text("6");

   app.gateway(
      Event::MessageCreate,
      &Message::new(900).in_channel(6).saying("hola"),
   );

   assert_eq!(under(app, 900), None);
});

scenario!(translates_through_kagi_with_a_token, |app| {
   kagi(app, 200);

   app.action().press(&Message::new(900).saying("hola"));

   assert_eq!(under(app, 900), translated(app, "hi there", "Español"));
});

scenario!(says_when_kagi_rejects_the_token, |app| {
   kagi(app, 401);

   app.action().press(&Message::new(900).saying("hola"));

   assert_eq!(app.toasts(), [
      "Translation failed: Kagi rejected the session token"
   ]);
   assert_eq!(under(app, 900), None);
});

scenario!(uses_google_once_kagi_runs_out_of_quota, |app| {
   kagi(app, 429);
   google(app, "hello", "es");

   app.action().press(&Message::new(900).saying("hola"));

   assert_eq!(under(app, 900), translated(app, "hello", "Spanish"));
});

scenario!(uses_google_for_kagi_without_a_token, |app| {
   app.setting("service").pick("kagi");
   google(app, "hello", "es");

   app.action().press(&Message::new(900).saying("hola"));

   assert_eq!(under(app, 900), translated(app, "hello", "Spanish"));
});

scenario!(uses_the_languages_for_received_messages, |app| {
   const PICKED: &str = "https://translate-pa.googleapis.com/v1/translate?params.client=gtx&\
                         dataTypes=TRANSLATION&key=AIzaSyDLEeFI5OtFBwYBIoK_jj5m32rZK5CkCXA&\
                         query.sourceLanguage=es&query.targetLanguage=de&query.text=hola";
   google(app, "wrong", "es");
   app.web(PICKED, 200, &Translated {
      translation:     "hallo",
      source_language: "es",
   });
   app.setting("receivedInput").text("es");
   app.setting("target").text(" de ");

   app.action().press(&Message::new(900).saying("hola"));

   assert_eq!(under(app, 900), translated(app, "hallo", "Spanish"));
});

const DEEPL: &str = "https://api-free.deepl.com/v2/translate";

/// `DeepL`'s answer to a translation.
#[derive(Serialize)]
struct DeeplTranslated {
   translations: [DeeplTranslation; 1],
}

#[derive(Serialize)]
struct DeeplTranslation {
   detected_source_language: &'static str,
   text:                     &'static str,
}

fn deepl(app: &App, url: &str, status: u16) {
   app.setting("deeplApiKey").text("synthetic-key");
   app.web(url, status, &DeeplTranslated {
      translations: [DeeplTranslation {
         detected_source_language: "ES",
         text:                     "good day",
      }],
   });
}

scenario!(translates_through_deepl_with_a_key, |app| {
   google(app, "hello", "es");
   deepl(app, DEEPL, 200);
   app.setting("service").pick("deepl");
   app.action().press(&Message::new(900).saying("hola"));
   assert_eq!(under(app, 900), translated(app, "good day", "Spanish"));

   app.setting("service").pick("deepl-pro");
   deepl(app, "https://api.deepl.com/v2/translate", 403);
   app.action().press(&Message::new(901).saying("hola"));
   assert_eq!(under(app, 901), None);
   assert_eq!(app.toasts(), [
      "Translation failed: Invalid DeepL API key or version"
   ]);
});

scenario!(uses_google_once_deepl_runs_out_of_quota, |app| {
   google(app, "hello", "es");
   deepl(app, DEEPL, 456);
   app.setting("service").pick("deepl");

   for id in [900, 901] {
      app.action().press(&Message::new(id).saying("hola"));
      assert_eq!(under(app, id), translated(app, "hello", "Spanish"));
   }
   assert_eq!(app.toasts(), [
      "DeepL API quota exceeded. Falling back to Google Translate"
   ]);
});

scenario!(goes_back_to_google_for_deepl_without_a_key, |app| {
   google(app, "hello", "es");
   app.setting("service").pick("deepl");

   for id in [900, 901] {
      app.action().press(&Message::new(id).saying("hola"));
      assert_eq!(under(app, id), translated(app, "hello", "Spanish"));
   }
   // Told once, since the first message picked Google for the second.
   assert_eq!(app.toasts(), [
      "DeepL API key is not set. Resetting to Google"
   ]);
});

scenario!(sends_messages_as_written_by_default, |app| {
   google(app, "hello", "es");
   assert_eq!(app.send("hola").as_deref(), Some("hola"));
   if desktop(app) {
      let button = app.button(MountSlot::ComposerActions);
      assert_eq!(button.label(), "Open Translate Modal");
      assert_eq!(button.color(), None);
   }
});

scenario!(translates_messages_before_sending_them, |app| {
   google(app, "hello", "es");
   app.setting("autoTranslate").switch(true);
   let sent = if desktop(app) { "hello" } else { "hola" };
   assert_eq!(app.send("hola").as_deref(), Some(sent));
   assert_eq!(app.send("").as_deref(), Some(""));
   if !desktop(app) {
      return;
   }

   let tooltip = ["Auto Translate Enabled"];
   let button = app.button(MountSlot::ComposerActions);
   assert!(button.color().is_some());
   assert_eq!(button.tooltips(), tooltip);

   app.setting("showAutoTranslateTooltip").switch(false);
   assert_eq!(app.send("hola").as_deref(), Some("hello"));
   assert_eq!(button.tooltips(), tooltip);

   app.web(TRANSLATE, 500, &());
   assert_eq!(app.send("hola").as_deref(), Some("hola"));
   assert_eq!(app.toasts(), ["Translation failed: Google answered 500"]);

   app.setting("autoTranslate").switch(false);
   assert_eq!(app.button(MountSlot::ComposerActions).color(), None);
   assert_eq!(app.send("hola").as_deref(), Some("hola"));
   assert_eq!(app.toasts().len(), 1);
});

scenario!(toggles_auto_translate_from_the_chat_bar, |app| {
   if !desktop(app) {
      return;
   }
   google(app, "hello", "es");
   let button = || app.button(MountSlot::ComposerActions);
   let on = || app.send("hola").as_deref() == Some("hello");

   button().press_right();
   assert!(on());
   let page = app.page();
   assert_eq!(page.title(), "Auto-Translate Enabled");
   assert_eq!(page.buttons(), ["Got it", "Disable Auto-Translate"]);
   page.press(1);
   assert!(!on());

   button().press_right();
   app.page().switch("Don't show this again", true);
   app.page().press(0);
   assert!(on());
   button().press_right();
   assert!(!on());

   // macOS and phones do not say which keys are held.
   if matches!(app.host(), Host::Linux | Host::Windows) {
      button().press_holding(HeldKeys {
         shift: true,
         ..HeldKeys::default()
      });
      assert!(on());
   }
});

scenario!(picks_languages_from_a_list, |app| {
   google(app, "hello", "es");
   if desktop(app) {
      app.button(MountSlot::ComposerActions).press();
   } else {
      app.setting("customize").press();
   }
   let page = app.page();
   assert_eq!(page.title(), "Translate");
   assert_eq!(page.texts()[..4], [
      "Language incoming messages are translated from",
      "Language incoming messages are translated to",
      "Language your messages are translated from",
      "Language your messages are translated to",
   ]);
   page.pick(0, "auto");
   page.pick(1, "es");
   app.web(TRANSLATE, 200, &Translated {
      translation:     "hola",
      source_language: "es",
   });
   app.action().press(&Message::new(900).saying("hola"));
   assert_eq!(under(app, 900), already_in(app, "Spanish"));

   if desktop(app) {
      page.switch("Auto Translate", true);
      assert_eq!(app.send("hello").as_deref(), Some("hola"));
   }
});

scenario!(translates_between_the_two_chinese_scripts, |app| {
   app.setting("target").text("zh-TW");
   google(app, "語言", "zh-CN");
   app.action().press(&Message::new(900).saying("语言"));
   assert_eq!(under(app, 900), translated(app, "語言", "zh-CN"));

   google(app, "語言文字", "zh-TW");
   app.action().press(&Message::new(901).saying("語言"));
   assert_eq!(under(app, 901), already_in(app, "zh-TW"));
});
