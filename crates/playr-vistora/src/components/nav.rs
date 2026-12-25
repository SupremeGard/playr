use gpui_kit::assets::IconName;

use crate::navigation::Page;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NavDestination {
    pub(crate) page: Page,
    pub(crate) label: &'static str,
    pub(crate) id: &'static str,
    pub(crate) icon: IconName,
}

pub(crate) const PRIMARY_NAV: &[NavDestination] = &[
    NavDestination {
        page: Page::Home,
        label: "Home",
        id: "home",
        icon: IconName::House,
    },
    NavDestination {
        page: Page::Explore,
        label: "Movies",
        id: "movies",
        icon: IconName::Clapperboard,
    },
    NavDestination {
        page: Page::TvShows,
        label: "TV shows",
        id: "tv-shows",
        icon: IconName::MonitorPlay,
    },
    NavDestination {
        page: Page::Watchlist,
        label: "My list",
        id: "my-list",
        icon: IconName::Bookmark,
    },
    NavDestination {
        page: Page::Downloads,
        label: "Downloads",
        id: "downloads",
        icon: IconName::Download,
    },
];

#[must_use]
pub(crate) const fn is_active(destination: &NavDestination, current: Page) -> bool {
    matches!(
        (destination.page, current),
        (Page::Home, Page::Home)
            | (Page::Explore, Page::Explore)
            | (Page::TvShows, Page::TvShows)
            | (Page::Watchlist, Page::Watchlist)
            | (Page::Downloads, Page::Downloads)
    )
}

#[cfg(test)]
mod tests {
    use super::{PRIMARY_NAV, is_active};
    use crate::navigation::Page;

    #[test]
    fn primary_nav_maps_labels_to_existing_routes() {
        let pairs: Vec<(&str, Page)> = PRIMARY_NAV
            .iter()
            .map(|destination| (destination.label, destination.page))
            .collect();
        assert_eq!(
            pairs,
            [
                ("Home", Page::Home),
                ("Movies", Page::Explore),
                ("TV shows", Page::TvShows),
                ("My list", Page::Watchlist),
                ("Downloads", Page::Downloads),
            ]
        );
        assert_eq!(PRIMARY_NAV.len(), 5, "primary nav exposes five tabs");
    }

    #[test]
    fn active_state_matches_destination_route_only() {
        let home = &PRIMARY_NAV[0];
        assert!(is_active(home, Page::Home));
        assert!(!is_active(home, Page::Settings));
        assert!(!is_active(home, Page::Search));
        let downloads = &PRIMARY_NAV[4];
        assert!(is_active(downloads, Page::Downloads));
        assert!(!is_active(downloads, Page::Home));
    }
}
