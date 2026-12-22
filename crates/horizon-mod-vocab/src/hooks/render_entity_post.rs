//! The `render_entity_post` hook: declarations the mod API generator reads (see `hooks/mod.rs`).

pub trait Hooks {
    /// After an entity that isn't living is drawn: once a frame for each entity whose
    /// `render_entity_pre` was asked and not canceled, after its model or the renderer a mod
    /// registered for its type. `kind`, `entity` and `draw` are as `render_entity_pre` has them;
    /// what it draws is kept, beside the entity's own drawing. Client-side. NeoForge has no event
    /// for it; Java mods mix into `EntityRenderDispatcher.submit`.
    #[hook(
        side = "client",
        contract = "listen",
        neoforge = "none (vanilla EntityRenderDispatcher.submit; Java mods mix into it)"
    )]
    fn render_entity_post();
}
