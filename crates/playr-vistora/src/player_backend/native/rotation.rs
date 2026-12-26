#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Rotation {
    #[default]
    None,
    Clockwise90,
    HalfTurn,
    Clockwise270,
}

impl Rotation {
    pub(crate) const fn from_degrees(degrees: i64) -> Option<Self> {
        let mut normalized = degrees % 360;
        if normalized < 0 {
            normalized += 360;
        }
        match normalized {
            0 => Some(Self::None),
            90 => Some(Self::Clockwise90),
            180 => Some(Self::HalfTurn),
            270 => Some(Self::Clockwise270),
            _ => None,
        }
    }

    pub(crate) const fn degrees(self) -> i32 {
        match self {
            Self::None => 0,
            Self::Clockwise90 => 90,
            Self::HalfTurn => 180,
            Self::Clockwise270 => 270,
        }
    }

    pub(crate) const fn add(self, other: Self) -> Self {
        match (self.degrees() + other.degrees()) % 360 {
            90 => Self::Clockwise90,
            180 => Self::HalfTurn,
            270 => Self::Clockwise270,
            _ => Self::None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RotationMechanism {
    VideoRotateProperty,
    TransposeFilter,
}

impl RotationMechanism {
    pub(crate) const fn select(gpu_presentation: bool) -> Self {
        if gpu_presentation {
            Self::VideoRotateProperty
        } else {
            Self::TransposeFilter
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RotationPlan {
    metadata: Rotation,
    user: Rotation,
}

impl RotationPlan {
    pub(crate) fn new(metadata_degrees: Option<i64>, user: Rotation) -> Self {
        Self {
            metadata: metadata_degrees
                .and_then(Rotation::from_degrees)
                .unwrap_or(Rotation::None),
            user,
        }
    }

    pub(crate) const fn effective(self) -> Rotation {
        self.metadata.add(self.user)
    }

    pub(crate) const fn user_video_rotate_property_value(self) -> &'static str {
        match self.user {
            Rotation::None => "0",
            Rotation::Clockwise90 => "90",
            Rotation::HalfTurn => "180",
            Rotation::Clockwise270 => "270",
        }
    }

    pub(crate) const fn filter_string(self) -> Option<&'static str> {
        match self.effective() {
            Rotation::None => None,
            Rotation::Clockwise90 => Some("transpose=clock"),
            Rotation::HalfTurn => Some("transpose=clock,transpose=clock"),
            Rotation::Clockwise270 => Some("transpose=cclock"),
        }
    }
}
