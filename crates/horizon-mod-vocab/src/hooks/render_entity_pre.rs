//! The `render_entity_pre` hook: declarations the mod API generator reads (see `hooks/mod.rs`).

pub trait Hooks {
    /// Before an entity that isn't living is drawn: once a frame for each dropped item, experience
    /// orb, projectile, thrown item, trident, firework, fishing bobber, boat, minecart, item frame,
    /// painting, cushion, falling block, primed TNT, end crystal, eye of ender, evoker fangs,
    /// ominous item spawner, display and mod's own general entity type the frame draws. One the
    /// frame culls is not asked. Mobs and players have `render_player_pre` and `render_living_pre`
    /// instead and are not asked here; armour stands and the ender dragon have neither.
    ///
    /// `kind` is its type (`minecraft:oak_boat`) and `entity` its render state, with the values of
    /// `register_entity_render_state_modifiers`; a dropped item's stack is in `entity.item`. `draw`
    /// starts at the entity's interpolated position, in blocks, not turned (as a registered
    /// renderer's does: turn it by `entity.yaw`), with the helpers block entities draw with
    /// (`cube`, `quad`, `block`, `item`, `model_part`); what it draws is kept.
    ///
    /// Cancel to skip the entity's own drawing this frame, that of a renderer a mod
    /// registered for its type (`register_entity_renderers`), the flames on it and its
    /// `render_entity_post`. A mod drawing a model of its own draws it here and cancels. What
    /// other passes draw stays: its shadow, its name tag, its leash and a bobber's line. The
    /// entity itself is untouched: it still ticks, collides and can be picked.
    ///
    /// Asked for every such entity in view, which can be thousands of dropped items: return early
    /// on `kind` for the types you don't handle. With no listener nothing is built for it.
    /// Client-side. NeoForge has no event for it; Java mods mix into
    /// `EntityRenderDispatcher.submit`.
    #[hook(
        side = "client",
        contract = "cancel",
        out = "canceled",
        neoforge = "none (vanilla EntityRenderDispatcher.submit; Java mods mix into it)"
    )]
    fn render_entity_pre();
}
