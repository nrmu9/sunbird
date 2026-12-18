use phoenix_runtime::{
   ImageControl,
   ImageLens,
   ImageRowEvent,
};
use plugin_harness::{
   App,
   Host,
   scenario,
};

const LENS: ImageLens = ImageLens {
   zoom:     2.0,
   size:     100.0,
   speed:    0.5,
   inverted: true,
   square:   false,
   nearest:  false,
};

/// Where the menu has a row the other clients lack.
fn sharpens(app: &App) -> bool {
   matches!(app.host(), Host::Windows)
}

fn slider(min: f64, max: f64, value: f64, decimals: u32, unit: &str) -> ImageControl {
   ImageControl::Slider {
      min,
      max,
      value,
      decimals,
      unit: unit.to_owned(),
   }
}

scenario!(starts_with_a_small_round_lens_and_its_rows, |app| {
   assert_eq!(app.lens(), Some(LENS));
   let mut rows = vec![
      ("Square Lens".to_owned(), ImageControl::Checkbox(false)),
      ("Zoom".to_owned(), slider(1.0, 50.0, 2.0, 3, "x")),
      ("Lens Size".to_owned(), slider(50.0, 1000.0, 100.0, 0, "")),
      ("Zoom Speed".to_owned(), slider(0.1, 5.0, 0.5, 3, "x")),
   ];
   if sharpens(app) {
      rows.insert(
         1,
         (
            "Nearest Neighbour".to_owned(),
            ImageControl::Checkbox(false),
         ),
      );
   }
   assert_eq!(app.image_rows(), rows);
});

scenario!(shows_the_pixels_where_the_client_can, |app| {
   app.setting("nearestNeighbour").switch(true);

   assert_eq!(
      app.lens(),
      Some(ImageLens {
         nearest: sharpens(app),
         ..LENS
      })
   );
   if sharpens(app) {
      app.use_image_row("Nearest Neighbour", ImageRowEvent::Toggled(false));
      assert_eq!(app.lens(), Some(LENS));
   }
});

scenario!(keeps_what_the_wheel_left_the_lens_at, |app| {
   app.lens_used(3.5, 250.0);

   assert_eq!(
      app.lens(),
      Some(ImageLens {
         zoom: 3.5,
         size: 250.0,
         ..LENS
      })
   );
   let (_, zoom) = app
      .image_rows()
      .into_iter()
      .find(|(label, _)| label == "Zoom")
      .unwrap();
   assert_eq!(zoom, slider(1.0, 50.0, 3.5, 3, "x"));
});

scenario!(starts_over_each_press_without_save_zoom_values, |app| {
   app.setting("saveZoomValues").switch(false);

   app.lens_used(3.5, 250.0);

   assert_eq!(app.lens(), Some(LENS));
});

scenario!(changes_the_lens_from_the_menu, |app| {
   app.use_image_row("Square Lens", ImageRowEvent::Toggled(true));
   app.use_image_row("Zoom", ImageRowEvent::Slid(7.25));
   app.use_image_row("Lens Size", ImageRowEvent::Slid(400.0));
   app.use_image_row("Zoom Speed", ImageRowEvent::Slid(1.5));

   assert_eq!(
      app.lens(),
      Some(ImageLens {
         zoom: 7.25,
         size: 400.0,
         speed: 1.5,
         square: true,
         ..LENS
      })
   );
   assert_eq!(app.image_rows()[0].1, ImageControl::Checkbox(true));
});

scenario!(takes_its_options_from_the_settings, |app| {
   app.setting("invertScroll").switch(false);
   app.setting("zoom").number(10.0);

   assert_eq!(
      app.lens(),
      Some(ImageLens {
         zoom: 10.0,
         inverted: false,
         ..LENS
      })
   );
});
