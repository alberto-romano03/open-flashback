use slint_build::{CompilerConfiguration, DefaultTranslationContext};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=lang");
    let mut config = CompilerConfiguration::new()
        .with_edition((1, 19))
        .with_default_translation_context(DefaultTranslationContext::None);
    // Slint stops with an error if there is no translation at all.
    let mut translated = false;
    for language in std::fs::read_dir("lang")? {
        let file = language?.path().join("LC_MESSAGES/flashback-ui.po");
        translated |= file.exists();
    }
    if translated {
        config = config.with_bundled_translations("lang");
    }
    slint_build::compile_with_config("ui/app.slint", config)?;
    Ok(())
}
