//! The mods' hooks around the drawing of each entity that isn't living: `render_entity_pre` and
//! `render_entity_post`, what `render_living_pre` and `render_living_post` are to mobs and players
//! (`native_mob_draw`).
//!
//! Each family of entities (boats, dropped items, ...) has a drawer of its own, which decides by
//! its own rules whether an entity is in view. So the pre hook is asked in the drawer, at the
//! point where it goes on to draw ([`Game::mod_entity_pre`]). The post hook is asked by whoever
//! called the drawer ([`Game::mod_entity_post`]): a drawer returns from many places, and none of
//! them can forget it that way. Between the two the entity waits in [`DRAWN`].

use super::{Game, native_block_entity_draw::BlockEntityDraw};
use glam::{DVec3, Mat4};
use horizon_client::{block_entity_render::diffuse_lights, mesher::Vertex};
use mod_api::{EntityRenderState, HookId, ItemRenderState};
use std::cell::RefCell;

/// What a drawer knows of the entity it is about to draw.
pub(in crate::game) struct Thing<'a> {
    pub id: u32,
    /// Its type (`minecraft:oak_boat`).
    pub kind: &'a str,
    /// Where the frame draws it, in the world.
    pub at: DVec3,
    pub partial: f32,
    /// Ticks lived plus the partial tick.
    pub age: f32,
    pub yaw: f32,
    pub pitch: f32,
    /// The light it is drawn in, packed as the entity pass packs it; none for the light of the
    /// block it is in.
    pub light: Option<u32>,
    /// A dropped item's own frame.
    pub item: Option<ItemRenderState>,
}

impl<'a> Thing<'a> {
    /// An entity that faces nowhere of its own.
    pub(in crate::game) fn new(id: u32, kind: &'a str, at: DVec3, age: f32, partial: f32) -> Self {
        Self {
            id,
            kind,
            at,
            partial,
            age: age + partial,
            yaw: 0.0,
            pitch: 0.0,
            light: None,
            item: None,
        }
    }

    pub(in crate::game) fn facing(self, yaw: f32, pitch: f32) -> Self {
        Self { yaw, pitch, ..self }
    }

    pub(in crate::game) fn lit(self, light: u32) -> Self {
        Self {
            light: Some(light),
            ..self
        }
    }
}

/// An entity whose pre hook let it be drawn, until its post hook.
struct Drawn {
    kind: String,
    state: EntityRenderState,
    at: DVec3,
    light: u32,
}

thread_local! {
    /// The entity being drawn on this thread, while a mod listens to `render_entity_post`.
    static DRAWN: RefCell<Option<Drawn>> = const { RefCell::new(None) };
}

impl Game<'_> {
    /// Asks the mods' `render_entity_pre` about the entity a drawer is about to draw, `thing`,
    /// which is made only when a mod listens. False when one canceled it: the drawer leaves it out.
    pub(in crate::game) fn mod_entity_pre<'a>(
        &self,
        camera: DVec3,
        out: &mut Vec<Vertex>,
        thing: impl FnOnce() -> Thing<'a>,
    ) -> bool {
        // Each entity in view, each frame, thousands of dropped items included.
        let pre = mod_api::__private::listened(HookId::RenderEntityPre);
        let post = mod_api::__private::listened(HookId::RenderEntityPost);
        if !pre && !post {
            return true;
        }
        let Thing {
            id,
            kind,
            at,
            partial,
            age,
            yaw,
            pitch,
            light,
            item,
        } = thing();
        let light = light.unwrap_or_else(|| {
            let [x, y, z] = at.to_array().map(|c| c.floor() as i32);
            horizon_client::block_entity_render::vertex_light(self.world.light(x, y, z))
        });
        let mut state: EntityRenderState = mod_api::__private::built::EntityRenderState {
            id,
            partial,
            age,
            yaw,
            pitch,
            living: None,
            item,
            values: Default::default(),
        }
        .into();
        if let Some(entity) = self.entity(id) {
            super::native_entity_render_state_modifiers::apply(self, entity, kind, &mut state);
        }
        if pre {
            // What the mod draws is this entity's to a shader pack too, not the last one's. Its
            // motion the drawer has marked by now. A text display's blends, and is marked so.
            if kind != "minecraft:text_display" {
                self.mark_entity(out.len(), kind);
            }
            let mut canceled = false;
            self.thing_draw(at - camera, at, partial, light, out, |draw| {
                self.native_render_entity_pre(kind, &state, draw, &mut canceled);
            });
            if canceled {
                return false;
            }
        }
        if post {
            DRAWN.set(Some(Drawn {
                kind: kind.into(),
                state,
                at,
                light,
            }));
        }
        true
    }

    /// Asks the mods' `render_entity_post` about the entity a drawer has just drawn: nothing when
    /// it drew none, was canceled, or no mod listens.
    pub(in crate::game) fn mod_entity_post(&self, camera: DVec3, out: &mut Vec<Vertex>) {
        let Some(drawn) = DRAWN.take() else {
            return;
        };
        let (at, partial) = (drawn.at, drawn.state.partial);
        self.thing_draw(at - camera, at, partial, drawn.light, out, |draw| {
            self.native_render_entity_post(&drawn.kind, &drawn.state, draw);
        });
    }

    /// Gives `hook` a draw at `feet` (relative to the camera), not turned, whose geometry is added
    /// to `out`; `at` is the same place in the world.
    fn thing_draw(
        &self,
        feet: DVec3,
        at: DVec3,
        partial: f32,
        light: u32,
        out: &mut Vec<Vertex>,
        hook: impl FnOnce(&mut BlockEntityDraw),
    ) {
        let mut draw = BlockEntityDraw::posed(
            partial,
            self.world.game_time,
            light,
            at.to_array().map(|c| c.floor() as i32),
            Mat4::from_translation(feet.as_vec3()),
            diffuse_lights(self.nether_lighting()),
            std::mem::take(out),
        )
        .animated(self.animation_time());
        hook(&mut draw);
        *out = draw.into_vertices();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{boats::Boat, native_entity_refs::tests::with_client_game};
    use mod_api::{ClientHost, Flow, Hooks, ModEntry, RenderEntityPostEvent, RenderEntityPreEvent};
    use mod_platform::testing::with_mods;
    use std::sync::{Arc, Mutex};

    type Log = Arc<Mutex<Vec<String>>>;

    /// Hides oak boats, and notes every entity it is asked about.
    struct HideBoats(Log);

    #[mod_api::__subscriptions]
    impl Hooks for HideBoats {
        fn render_entity_pre(
            &self,
            _: &dyn ClientHost,
            event: &mut RenderEntityPreEvent<'_>,
        ) -> Flow {
            self.0.lock().unwrap().push(format!("pre {}", event.kind));
            if event.kind == "minecraft:oak_boat" {
                return Flow::Cancel;
            }
            Flow::Continue
        }
        fn render_entity_post(&self, _: &dyn ClientHost, event: &mut RenderEntityPostEvent<'_>) {
            self.0.lock().unwrap().push(format!("post {}", event.kind));
        }
    }

    /// A canceled boat draws nothing and gets no post hook; a spruce one beside it draws as it
    /// does without the mod, with both hooks.
    #[test]
    #[ignore = "daily"]
    fn a_mod_hides_one_type_of_boat() {
        let camera = DVec3::new(0.0, 65.0, 0.0);
        let frame = |game: &mut Game<'_>, woods: &[&str]| {
            game.boats.clear();
            for (id, wood) in (100..).zip(woods) {
                let at = horizon_core::geometry::Vec3::new(0.0, 64.0, 4.0);
                game.boats.push(Boat::new(id, (*wood).into(), at, 0.0));
            }
            let mut out = Vec::new();
            game.joined_geometry(camera, 1.0, None, &mut out, &mut Vec::new());
            out.len()
        };
        let mut spruce = 0;
        with_client_game(|game| spruce = frame(game, &["spruce"]));
        assert_ne!(spruce, 0);
        let log: Log = Arc::default();
        let mods: mod_api::Mods =
            vec![ModEntry::new("hide", Box::new(HideBoats(log.clone())))].into();
        with_mods(mods, || {
            with_client_game(|game| assert_eq!(frame(game, &["oak", "spruce"]), spruce));
        });
        assert_eq!(
            *log.lock().unwrap(),
            [
                "pre minecraft:oak_boat",
                "pre minecraft:spruce_boat",
                "post minecraft:spruce_boat"
            ]
        );
    }
}
