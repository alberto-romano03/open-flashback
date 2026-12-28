# Translating

The app is in English. No other language exists yet, but every text can be translated. At the start the app uses the
language of Windows if there is a translation for it, and English otherwise.

## Add a language

The example is Italian, `it`.

1. Copy `crates/ui/lang/flashback-ui.pot` to `crates/ui/lang/it/LC_MESSAGES/flashback-ui.po`.
2. Set `Language: it` in its first entry, and `Plural-Forms` to the rule of the language, for example
   `nplurals=2; plural=(n != 1);`.
3. Translate, by hand or with a program like [Poedit](https://poedit.net).
4. Build the app. The new language is found and built in.

`{}`, `{0}` and `{n}` stand for names and numbers. Keep them; numbered ones may change places.

## When texts change

- Texts on pages are written as `@tr("…")`. What the engine reports has its words in `crates/ui/ui/texts.slint`.
- Run `./scripts/texts.ps1` after changing a text. It writes the template again.
- `crates/ui/tests/translations.rs` fails if a text on a page cannot be translated or is missing in the template.

## Limits

- The bundled fonts cover Western European languages. Others need fonts with more letters in `crates/ui/assets/fonts`.
- Reasons that come from Windows or a library appear as they are, for example why a file cannot be opened.
- Film names and folder names are not translated.
