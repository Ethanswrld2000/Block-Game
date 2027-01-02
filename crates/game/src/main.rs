//! Game client entry point. Each system lives in its own plugin.

mod airship;
mod astral;
mod atmosphere;
mod avatar;
mod autoshot;
mod bench;
mod boat;
mod book;
mod blocks;
mod camera;
mod chunk_mesh;
mod clock;
mod clouds;
mod collide;
mod combat;
mod controls;
mod creatures;
mod farming;
mod lightning;
mod swing_trail;
mod lod;
mod lost;
mod map;
mod menu;
mod notice;
mod npc;
mod pickups;
mod places;
mod portal;
mod potion;
mod player;
mod pov;
mod precipitation;
mod prism;
mod cover;
mod progress;
mod debug;
mod delve;
mod dungeon;
mod ghost_ship;
mod glowcaps;
mod guide;
mod hands;
mod hud;
mod cast;
mod chest_lid;
mod chop;
mod interact;
mod inventory;
mod item_3d;
mod item_art;
mod item_model;
mod items;
mod quality;
mod journey;
mod lines;
mod cutscene;
mod story;
mod encounter;
mod save;
mod settings;
mod shrine;
mod waystone;
mod sky;
mod sound;
mod station;
mod theme;
mod survival;
mod swing;
mod torches;
mod weather;
mod weather_dial;
mod weather_hud;
mod wakes;
mod wind;
mod wind_streaks;
mod world;
mod tensillator;
mod watcher;
mod bat;
mod fish;
mod wizard;
mod mermaid;
mod serpent;
mod fur;
mod gorilla;
mod worm;
mod crawler;
mod spider;
mod rope;
mod velocity;

use bevy::prelude::*;

fn main() {
    App::new()
        .add_plugins(
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "Legacy".into(),
                        ..default()
                    }),
                    ..default()
                })
                // Pixel-art textures: no blurring between texels.
                .set(ImagePlugin::default_nearest()),
        )
        .add_plugins((theme::ThemePlugin, menu::MenuPlugin))
        .add_plugins((
            blocks::BlocksPlugin,
            camera::FlyCameraPlugin,
            save::SavePlugin,
            world::WorldPlugin,
            interact::InteractPlugin,
            chop::ChopPlugin,
            debug::DebugOverlayPlugin,
            autoshot::AutoShotPlugin,
        ))
        .add_plugins((
            clock::ClockPlugin,
            weather::WeatherPlugin,
            wind::WindPlugin,
            wakes::WakesPlugin,
            wind_streaks::WindStreaksPlugin,
            sky::SkyPlugin,
            atmosphere::AtmospherePlugin,
            clouds::CloudPlugin,
            weather_hud::WeatherHudPlugin,
            weather_dial::WeatherDialPlugin,
            precipitation::PrecipitationPlugin,
            cover::CoverPlugin,
            lightning::LightningPlugin,
            swing_trail::SwingTrailPlugin,
            lod::LodPlugin,
        ))
        .add_plugins((
            items::ItemsPlugin,
            item_art::ItemArtPlugin,
            item_3d::Item3dPlugin,
            potion::PotionPlugin,
            player::PlayerPlugin,
            hands::HandsPlugin,
            pov::PovPlugin,
            torches::TorchPlugin,
            chest_lid::ChestLidPlugin,
            glowcaps::GlowcapPlugin,
            hud::HudPlugin,
            survival::SurvivalPlugin,
            inventory::InventoryPlugin,
        ))
        .add_plugins((creatures::CreaturesPlugin, places::PlacesPlugin, progress::ProgressPlugin, station::StationPlugin, airship::AirshipPlugin, boat::BoatPlugin, mermaid::MermaidPlugin, settings::SettingsPlugin, sound::SoundPlugin, bench::BenchPlugin, npc::NpcPlugin, avatar::AvatarPlugin, combat::CombatPlugin, dungeon::DungeonPlugin))
        .add_plugins((astral::AstralPlugin, worm::WormPlugin, watcher::WatcherPlugin, tensillator::TensillatorPlugin, bat::BatPlugin, fish::FishPlugin, wizard::WizardPlugin, portal::PortalPlugin, serpent::SerpentPlugin, ghost_ship::GhostShipPlugin, prism::PrismPlugin, spider::SpiderPlugin, gorilla::GorillaPlugin, rope::RopePlugin, velocity::VelocityPlugin))
        .add_plugins((delve::DelvePlugin, cast::CastPlugin, lines::LinesPlugin, encounter::EncounterPlugin, cutscene::CutscenePlugin, story::StoryPlugin, map::MapPlugin, farming::FarmingPlugin, book::BookPlugin, journey::JourneyPlugin, guide::GuidePlugin, shrine::ShrinePlugin, pickups::PickupsPlugin, waystone::WaystonePlugin, notice::NoticePlugin))
        .add_plugins(fur::FurPlugin)
        .run();
    menu::relaunch_to_title();
}
