# epaint, as Mendy CAD uses it

This is epaint 0.36.2 from <https://github.com/emilk/egui> (MIT or Apache 2.0),
unchanged except for `REWRITE` in `src/text/fonts.rs`: a function the program
may set, which is given each text before it is laid out and may give another in
its place. Mendy CAD shows its interface in other languages through it
(`crates/app/src/lang.rs`), so that the code of the interface stays as it is.

For a newer egui: copy that version's epaint here and add `REWRITE` again.
