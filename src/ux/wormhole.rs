use super::*;
use bevy::{
    ecs::system::SystemParam,
    ui::{ComputedNode, FocusPolicy, UiGlobalTransform},
};

const HANDOFF: f32 = 2.45;
const FADE: f32 = 0.48;

#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
pub(crate) struct TunnelMaterial {
    #[uniform(0)]
    motion: Vec4,
    #[uniform(0)]
    origin: Vec4,
}
impl UiMaterial for TunnelMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/ui/wormhole.wgsl".into()
    }
}

#[derive(Resource, Default)]
pub(crate) struct Travel(Option<Trip>);
struct Trip {
    destination: Option<Destination>,
    pocket: bool,
    age: f32,
    root: Entity,
    hero: Entity,
    label: Entity,
    texture: Handle<TunnelMaterial>,
    origin: Vec2,
    height: f32,
    aspect: f32,
}

#[derive(SystemParam)]
pub(crate) struct TravelUi<'w, 's> {
    pub(crate) travel: ResMut<'w, Travel>,
    windows: Query<'w, 's, &'static Window, With<PrimaryWindow>>,
    portraits: Query<
        'w,
        's,
        (
            Entity,
            &'static ImageNode,
            &'static ComputedNode,
            &'static UiGlobalTransform,
        ),
        With<HubWalker>,
    >,
    materials: ResMut<'w, Assets<TunnelMaterial>>,
}
enum Destination {
    Menu(Action),
    Pocket,
}

impl Travel {
    pub(crate) fn active(&self) -> bool {
        self.0.is_some()
    }
    pub(crate) fn take_arrival(&mut self) -> Option<Action> {
        let trip = self.0.as_mut()?;
        if trip.age < HANDOFF || !matches!(trip.destination, Some(Destination::Menu(_))) {
            return None;
        }
        let Some(Destination::Menu(action)) = trip.destination.take() else {
            unreachable!()
        };
        Some(action)
    }
    pub(crate) fn pocket_age(&self) -> Option<f32> {
        self.0
            .as_ref()
            .filter(|trip| trip.pocket)
            .map(|trip| trip.age)
    }
    pub(crate) fn pocket_arrival(&mut self) -> bool {
        let Some(trip) = self.0.as_mut() else {
            return false;
        };
        if trip.age < HANDOFF || !matches!(trip.destination, Some(Destination::Pocket)) {
            return false;
        }
        trip.destination = None;
        true
    }
}

impl TravelUi<'_, '_> {
    pub(crate) fn begin(&mut self, c: &mut Commands, a: &AssetServer, save: &Save, action: Action) {
        self.begin_trip(c, a, save, Destination::Menu(action), None);
    }

    pub(crate) fn begin_pocket(
        &mut self,
        c: &mut Commands,
        a: &AssetServer,
        save: &Save,
        origin: Vec2,
        exiting: bool,
    ) {
        self.begin_trip(c, a, save, Destination::Pocket, Some((origin, exiting)));
    }

    fn begin_trip(
        &mut self,
        c: &mut Commands,
        a: &AssetServer,
        save: &Save,
        destination: Destination,
        pocket: Option<(Vec2, bool)>,
    ) {
        let viewport = self
            .windows
            .single()
            .map(|window| {
                Vec2::new(
                    window.physical_width() as f32,
                    window.physical_height() as f32,
                )
            })
            .unwrap_or(Vec2::new(1280., 720.))
            .max(Vec2::ONE);
        let mut origin = Vec2::new(0.50, 0.47);
        let mut height = 0.30;
        let skin = save
            .0
            .pointer("/allans/equipped")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("player1");
        let mut image = ImageNode {
            rect: Some(allan_frame_rect(0)),
            ..ImageNode::new(a.load(format!("sprites/allan/{skin}.webp")))
        };
        if let Some((point, _)) = pocket {
            origin = point.clamp(Vec2::splat(0.10), Vec2::splat(0.90));
            height = 0.16;
        } else if let Some((entity, current, node, transform)) = self
            .portraits
            .iter()
            .find(|(_, _, node, _)| node.size().y > 0.)
        {
            origin = (transform.to_scale_angle_translation().2 / viewport)
                .clamp(Vec2::splat(0.08), Vec2::splat(0.92));
            height = (node.size().y / viewport.y).clamp(0.15, 0.55);
            image = current.clone();
            image.color = Color::WHITE;
            c.entity(entity).insert(Visibility::Hidden);
        }
        let aspect = viewport.x / viewport.y;
        let texture = self.materials.add(TunnelMaterial {
            motion: Vec4::new(0., aspect, 0.001, 0.),
            origin: origin.extend(0.).extend(0.),
        });
        let root = c
            .spawn((
                Name::new("Wormhole transition"),
                GlobalZIndex(400),
                FocusPolicy::Block,
                BackgroundColor(Color::NONE),
                Node {
                    position_type: PositionType::Absolute,
                    width: Val::Percent(100.),
                    height: Val::Percent(100.),
                    ..default()
                },
            ))
            .id();
        c.entity(root).with_child((
            MaterialNode(texture.clone()),
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.),
                height: Val::Percent(100.),
                ..default()
            },
        ));
        let hero = c
            .spawn((
                image,
                UiTransform::from_translation(Val2::percent(-50., -50.)),
                Node {
                    position_type: PositionType::Absolute,
                    top: Val::Percent(origin.y * 100.),
                    left: Val::Percent(origin.x * 100.),
                    height: Val::Percent(height * 100.),
                    aspect_ratio: Some(879. / 1185.),
                    ..default()
                },
            ))
            .id();
        c.entity(root).add_child(hero);
        let label = txt(
            c,
            root,
            match pocket {
                Some((_, true)) => "RETURNING TO THE ARENA",
                Some((_, false)) => "ENTERING THE BACKROOMS",
                None if matches!(destination, Destination::Menu(Action::ResultsShop)) => {
                    "RETURNING TO THE SHOP"
                }
                None => "TRAVELLING TO THE SHOP",
            },
            19.,
        );
        c.entity(label).insert((
            Visibility::Hidden,
            TextLayout::new_with_no_wrap(),
            bevy::ui::widget::TextShadow::default(),
            Node {
                position_type: PositionType::Absolute,
                left: Val::Percent(50.),
                bottom: Val::Percent(8.),
                ..default()
            },
            UiTransform::from_translation(Val2::percent(-50., 0.)),
        ));
        self.travel.0 = Some(Trip {
            destination: Some(destination),
            pocket: pocket.is_some(),
            age: 0.,
            root,
            hero,
            label,
            texture,
            origin,
            height,
            aspect,
        });
    }
}

pub(crate) fn animate(
    time: Res<Time>,
    mut c: Commands,
    mut travel: ResMut<Travel>,
    mut materials: ResMut<Assets<TunnelMaterial>>,
    mut backgrounds: Query<&mut BackgroundColor>,
    mut heroes: Query<(&mut Node, &mut UiTransform, &mut ImageNode)>,
) {
    let Some(trip) = travel.0.as_mut() else {
        return;
    };
    trip.age += time.delta_secs().min(0.075);
    let t = trip.age;
    if t >= HANDOFF + FADE && trip.destination.is_none() {
        c.entity(trip.root).despawn();
        travel.0 = None;
        return;
    }
    let ease = |x: f32| {
        let x = x.clamp(0., 1.);
        x * x * (3. - 2. * x)
    };
    let dive = ease((t - 0.35) / 0.75);
    let fall = ((t - 1.05) / 1.40).clamp(0., 1.);
    let fade = 1. - ease((t - HANDOFF) / FADE);
    let portal = trip.origin + Vec2::new(0.075, 0.12);
    let center = portal.lerp(Vec2::splat(0.5), dive);
    if let Ok(mut background) = backgrounds.get_mut(trip.root) {
        background.0 = Color::srgba(0.025, 0.014, 0.09, 0.78 * ease(t / 0.42) * fade);
    }
    if let Some(material) = materials.get_mut(&trip.texture) {
        material.motion = Vec4::new(
            t,
            trip.aspect,
            0.016 + 0.070 * ease((t - 0.19) / 0.38) + 0.914 * ease((t - 0.56) / 0.53),
            fade,
        );
        material.origin = center.extend(0.).extend(0.);
    }
    if let Ok((mut node, mut transform, mut image)) = heroes.get_mut(trip.hero) {
        let jump = 0.17 * (std::f32::consts::PI * ((t - 0.18) / 0.93).clamp(0., 1.)).sin();
        let zoom = 1. + if trip.pocket { 1.5 } else { 0.48 } * ease(t / 0.40);
        let position = trip.origin.lerp(center, dive)
            + Vec2::new(0.10 * fall * (fall * 6.).sin(), -jump + 0.08 * fall);
        node.top = Val::Percent(position.y * 100.);
        node.left = Val::Percent(position.x * 100.);
        node.height =
            Val::Percent(100. * trip.height * (zoom * (1. - dive) + dive * (0.74 - fall * 0.50)));
        transform.rotation = Rot2::radians(-0.28 * dive + fall * 3.4);
        image.rect = Some(allan_frame_rect(if t < 0.18 {
            0
        } else {
            (t * 8.) as usize % 5
        }));
        image.color = Color::srgba(1., 1., 1., fade * (1. - ease((fall - 0.83) / 0.17)));
    }
    if t >= 1. && t - time.delta_secs().min(0.075) < 1. {
        c.entity(trip.label).insert(Visibility::Inherited);
    }
    if t >= HANDOFF && t - time.delta_secs().min(0.075) < HANDOFF {
        c.entity(trip.label).insert(Visibility::Hidden);
    }
}
