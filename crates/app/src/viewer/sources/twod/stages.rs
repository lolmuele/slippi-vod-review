//! Stage geometry for the 2D renderer, in Melee world units (x right, y up, 0 = stage centre).
//!
//! Heights and ledges were measured from replays (where grounded players stand on each surface,
//! ledge-hang positions): the fixtures plus the owner's library (61 Yoshi's Story and 151
//! Fountain of Dreams games). Blast zones are the commonly listed values. Shapes below the
//! surfaces (the stage body) are decoration and only approximate.

use svr_core::melee;

/// A thin platform the players can stand on and drop through.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Platform {
    pub left: f32,
    pub right: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlastZones {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
}

/// Which side platform of Fountain of Dreams (they move; their height comes from the replay).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FodSide {
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stage {
    pub id: u16,
    pub name: &'static str,
    /// The main stage's top surface, ledge to ledge (`y` = surface height at the centre).
    pub main: Platform,
    /// Extra height of the main surface at the ledges (Fountain of Dreams' raised edges).
    pub edge_rise: f32,
    /// How deep the drawn stage body goes below the main surface.
    pub depth: f32,
    pub platforms: Vec<Platform>,
    /// Fountain of Dreams' moving side platforms: x extent only, height per frame.
    pub fod_platforms: Option<[(FodSide, f32, f32); 2]>,
    pub blast: BlastZones,
    /// False for the fallback of stages without geometry: then only the players are drawn.
    pub known: bool,
}

impl Stage {
    /// The area the fixed camera shows: the stage plus room for recoveries and launches.
    pub fn camera_box(&self) -> (f32, f32, f32, f32) {
        let top = self
            .platforms
            .iter()
            .map(|p| p.y)
            .fold(self.main.y + 40.0, f32::max)
            + 50.0;
        let half = self.main.right.max(-self.main.left) + 75.0;
        (-half, half, self.main.y - 70.0, top)
    }
}

/// Fountain of Dreams side-platform height (collision surface) for a height reported in the
/// replay's FoD platform event. Measured over 151 games: surface = 0.75 × event + 1.125 exactly
/// (event 20 → 16.125 and 28 → 22.125, the heights at the start of every game).
pub fn fod_surface(event_height: f32) -> f32 {
    0.75 * event_height + 1.125
}

/// Event heights of FoD's side platforms before their first move.
pub const FOD_START_LEFT: f32 = 20.0;
pub const FOD_START_RIGHT: f32 = 28.0;

fn sym(left: f32, right: f32, y: f32) -> [Platform; 2] {
    [
        Platform {
            left: -right,
            right: -left,
            y,
        },
        Platform { left, right, y },
    ]
}

fn top(half: f32, y: f32) -> Platform {
    Platform {
        left: -half,
        right: half,
        y,
    }
}

/// Geometry of a stage by (internal) stage id. Stages without data get a fallback with
/// `known == false` and a flat Final Destination-sized ground at y = 0 for the camera.
pub fn stage(id: u16) -> Stage {
    let name = melee::stage_name(id).unwrap_or("Unknown stage");
    let main = |half: f32, y: f32| top(half, y);
    match id {
        // Fountain of Dreams: the side platforms move (FoD platform events, Slippi ≥ 3.18).
        2 => Stage {
            id,
            name,
            main: main(63.35, 0.0),
            edge_rise: 0.62,
            depth: 45.0,
            platforms: vec![top(14.25, 42.75)],
            fod_platforms: Some([(FodSide::Left, -49.5, -21.0), (FodSide::Right, 21.0, 49.5)]),
            blast: BlastZones {
                left: -198.75,
                right: 198.75,
                top: 202.5,
                bottom: -146.25,
            },
            known: true,
        },
        // Pokémon Stadium (transformations aren't drawn in v1).
        3 => Stage {
            id,
            name,
            main: main(87.75, 0.0),
            edge_rise: 0.0,
            depth: 30.0,
            platforms: sym(25.0, 55.0, 25.0).to_vec(),
            fod_platforms: None,
            blast: BlastZones {
                left: -230.0,
                right: 230.0,
                top: 180.0,
                bottom: -111.0,
            },
            known: true,
        },
        // Yoshi's Story (the main surface slopes slightly near the ledges; drawn flat).
        8 => Stage {
            id,
            name,
            main: main(56.0, 0.0),
            edge_rise: 0.0,
            depth: 40.0,
            platforms: [sym(28.0, 59.5, 23.45).as_slice(), &[top(15.75, 42.0)]].concat(),
            fod_platforms: None,
            blast: BlastZones {
                left: -175.7,
                right: 173.6,
                top: 168.0,
                bottom: -91.0,
            },
            known: true,
        },
        // Dream Land: the side platforms differ by 0.1 in height.
        28 => Stage {
            id,
            name,
            main: main(77.27, 0.01),
            edge_rise: 0.0,
            depth: 45.0,
            platforms: vec![
                Platform {
                    left: -61.6,
                    right: -31.6,
                    y: 30.14,
                },
                Platform {
                    left: 31.6,
                    right: 63.2,
                    y: 30.24,
                },
                top(19.1, 51.43),
            ],
            fod_platforms: None,
            blast: BlastZones {
                left: -255.0,
                right: 255.0,
                top: 250.0,
                bottom: -123.0,
            },
            known: true,
        },
        31 => Stage {
            id,
            name,
            main: main(68.4, 0.0),
            edge_rise: 0.0,
            depth: 35.0,
            platforms: [sym(20.0, 57.6, 27.2).as_slice(), &[top(18.8, 54.4)]].concat(),
            fod_platforms: None,
            blast: BlastZones {
                left: -224.0,
                right: 224.0,
                top: 200.0,
                bottom: -108.8,
            },
            known: true,
        },
        32 => Stage {
            id,
            name,
            main: main(85.5657, 0.0),
            edge_rise: 0.0,
            depth: 55.0,
            platforms: Vec::new(),
            fod_platforms: None,
            blast: BlastZones {
                left: -246.0,
                right: 246.0,
                top: 188.0,
                bottom: -140.0,
            },
            known: true,
        },
        _ => Stage {
            id,
            name,
            main: main(85.0, 0.0),
            edge_rise: 0.0,
            depth: 0.0,
            platforms: Vec::new(),
            fod_platforms: None,
            blast: BlastZones {
                left: -250.0,
                right: 250.0,
                top: 200.0,
                bottom: -140.0,
            },
            known: false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legal_stages_have_geometry() {
        for id in [2, 3, 8, 28, 31, 32] {
            let s = stage(id);
            assert!(s.known, "{id}");
            assert!(s.main.left < 0.0 && s.main.right > 0.0, "{id}");
            assert!(s.blast.left < s.main.left && s.blast.right > s.main.right, "{id}");
            assert!(s.blast.bottom < s.main.y && s.blast.top > s.main.y, "{id}");
            for p in &s.platforms {
                assert!(p.left < p.right && p.y > s.main.y, "{id}");
                assert!(
                    p.left >= s.main.left - 10.0 && p.right <= s.main.right + 10.0,
                    "{id}"
                );
            }
            let (l, r, b, t) = s.camera_box();
            assert!(
                l < s.main.left && r > s.main.right && b < s.main.y && t > 54.4,
                "{id}"
            );
        }
        assert!(!stage(84).known);
        assert_eq!(stage(84).name, "Home-Run Contest");
        assert_eq!(stage(999).name, "Unknown stage");
    }

    #[test]
    fn fod_heights_match_the_measured_start_heights() {
        assert_eq!(fod_surface(FOD_START_LEFT), 16.125);
        assert_eq!(fod_surface(FOD_START_RIGHT), 22.125);
        assert_eq!(fod_surface(35.0), 27.375);
        assert_eq!(fod_surface(15.0), 12.375);
    }
}
