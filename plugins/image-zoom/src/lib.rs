use std::cell::RefCell;

use sunbird::plugin::{
   log::{
      Level,
      write,
   },
   settings::{
      Value,
      set,
   },
   ui::{
      ImageControl,
      ImageLens,
      ImageSlider,
      Mounted,
      add_image_lens,
      add_image_row,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "saveZoomValues",
      title = "Save Zoom Values",
      description = "Whether to save zoom and lens size values",
      default = true
   )]
   save:     bool,
   #[setting(
      key = "invertScroll",
      title = "Invert Scroll",
      description = "Invert scroll",
      default = true
   )]
   inverted: bool,
   #[setting(
      key = "nearestNeighbour",
      title = "Nearest Neighbour",
      description = "Use Nearest Neighbour Interpolation when scaling images (Windows only)",
      default = false
   )]
   nearest:  bool,
   #[setting(
      key = "square",
      title = "Square",
      description = "Make the lens square",
      default = false
   )]
   square:   bool,
   #[setting(
      key = "zoom",
      title = "Zoom",
      description = "Zoom of the lens",
      default = 2.0,
      slider(min = 1.0, max = 50.0, step = 0.01, marks = [1.0, 5.0, 10.0, 20.0, 30.0, 40.0, 50.0])
   )]
   zoom:     f64,
   #[setting(
      key = "size",
      title = "Size",
      description = "Radius / Size of the lens",
      default = 100.0,
      slider(
         min = 50.0,
         max = 1000.0,
         step = 1.0,
         marks = [50.0, 100.0, 250.0, 500.0, 750.0, 1000.0]
      )
   )]
   size:     f64,
   #[setting(
      key = "zoomSpeed",
      title = "Zoom Speed",
      description = "How fast the zoom / lens size changes",
      default = 0.5,
      slider(min = 0.1, max = 5.0, step = 0.01, marks = [0.1, 0.5, 1.0, 2.0, 3.0, 4.0, 5.0])
   )]
   speed:    f64,
}

thread_local! {
   static MOUNTED: RefCell<Vec<Mounted>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Zoom {
   Lens,
   Square,
   Nearest,
   Zoom,
   Size,
   Speed,
}

fn mount(options: &Options) -> Result<(), String> {
   let lens = |nearest| {
      add_image_lens(Zoom::Lens.into(), ImageLens {
         zoom: options.zoom.max(1.0),
         size: options.size.max(50.0),
         speed: options.speed.max(0.1),
         inverted: options.inverted,
         square: options.square,
         nearest,
      })
   };
   let sharp = lens(true);
   let sharpens = sharp.is_ok();
   let lens = match sharp {
      Ok(sharp) if options.nearest => sharp,
      _ => lens(false).map_err(|err| err.name().to_owned())?,
   };
   let slider = |min, max, value, decimals, unit: &str| {
      ImageControl::Slider(ImageSlider {
         min,
         max,
         value,
         decimals,
         unit: unit.to_owned(),
      })
   };
   let rows = [
      (
         Zoom::Square,
         "Square Lens",
         ImageControl::Checkbox(options.square),
      ),
      (
         Zoom::Nearest,
         "Nearest Neighbour",
         ImageControl::Checkbox(options.nearest),
      ),
      (Zoom::Zoom, "Zoom", slider(1.0, 50.0, options.zoom, 3, "x")),
      (
         Zoom::Size,
         "Lens Size",
         slider(50.0, 1000.0, options.size, 0, ""),
      ),
      (
         Zoom::Speed,
         "Zoom Speed",
         slider(0.1, 5.0, options.speed, 3, "x"),
      ),
   ];
   let mut mounted = vec![lens];
   for (tag, label, control) in rows {
      if matches!(tag, Zoom::Nearest) && !sharpens {
         continue;
      }
      match add_image_row(tag.into(), label, &control) {
         Ok(row) => mounted.push(row),
         Err(err) => {
            write(
               Level::Warn,
               &format!("no {label} in the menu: {}", err.name()),
            )
         },
      }
   }
   MOUNTED.set(mounted);
   Ok(())
}

struct ImageZoom;

#[sunbird_sdk::plugin(
   platform: ["windows-x86_64", "linux-x86_64"],
   settings: Options,
   tags: Zoom,
   grants: [],
   description: "Lets you zoom in to images and gifs. Use scroll wheel to zoom in and shift + scroll wheel to increase lens radius / size",
   version: "1.0.0",
   min_sunbird: "2026.12.18.0650",
   author: "Aria",
)]
impl Plugin for ImageZoom {
   async fn init() -> Result<(), String> {
      mount(&Options::load())
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      if let Err(err) = mount(&options) {
         write(Level::Warn, &format!("no lens: {err}"));
      }
   }

   async fn lens_changed(_tag: Zoom, zoom: f64, size: f64) {
      if Options::load().save {
         set("zoom", &Value::Number(zoom));
         set("size", &Value::Number(size));
      }
   }

   async fn image_row_toggled(tag: Zoom, on: bool) {
      let key = match tag {
         Zoom::Nearest => "nearestNeighbour",
         _ => "square",
      };
      set(key, &Value::Switch(on));
   }

   async fn image_row_slid(tag: Zoom, value: f64) {
      let key = match tag {
         Zoom::Zoom => "zoom",
         Zoom::Size => "size",
         Zoom::Speed => "zoomSpeed",
         Zoom::Lens | Zoom::Square | Zoom::Nearest => return,
      };
      set(key, &Value::Number(value));
   }
}
