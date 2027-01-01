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
pub(crate) fn is_active(destination: &NavDestination, current: Page) -> bool {
    destination.page == current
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

    const ALL_PAGES: [Page; 14] = [
        Page::Home,
        Page::Explore,
        Page::TvShows,
        Page::Search,
        Page::Watchlist,
        Page::ContinueWatching,
        Page::History,
        Page::Downloads,
        Page::Statistics,
        Page::Library,
        Page::Settings,
        Page::Details,
        Page::Collection,
        Page::Player,
    ];

    #[test]
    fn active_state_matches_page_equality_for_every_page_case() {
        for destination in PRIMARY_NAV {
            for current in ALL_PAGES {
                assert_eq!(
                    is_active(destination, current),
                    destination.page == current,
                    "destination {:?} on {current:?}",
                    destination.page
                );
            }
            let active: Vec<Page> = ALL_PAGES
                .into_iter()
                .filter(|current| is_active(destination, *current))
                .collect();
            assert_eq!(
                active,
                [destination.page],
                "only the destination's own page is active for {:?}",
                destination.page
            );
        }
    }
}
