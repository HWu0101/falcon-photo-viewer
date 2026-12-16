    use super::*;

    /// Falsifier: point Check for updates anywhere but the fixed latest-release page of this repository.
    #[test]
    fn about_releases_link_is_the_fixed_latest_release_url() {
        assert_eq!(target(3), Some(RELEASES));
        assert!(RELEASES.starts_with(REPOSITORY));
        assert!(RELEASES.ends_with("/releases/latest"));
        assert_eq!(target(4), None);
    }
