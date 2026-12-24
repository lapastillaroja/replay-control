"""
Tests for Phase 1: Update check + notification.

Verifies the update banner, check button, channel switching,
and skip functionality on the Settings page.
"""

from playwright.sync_api import expect

from conftest import (
    MOCK_BETA_VERSION,
    MOCK_STABLE_VERSION,
    SEL_BANNER,
    SEL_CHANNEL_SELECT,
    click_check,
    confirm_in_app_dialog,
    get_pi_version,
    goto_settings,
    set_channel,
    wait_for_banner,
    wait_for_banner_text,
)
from mock_github import MOCK_MAJOR_VERSION


class TestUpdateBanner:

    def test_major_upgrade_is_informational(self, clean_pi, page):
        goto_settings(page)
        click_check(page)
        banner = wait_for_banner(page)
        notice = page.locator(".major-upgrade")
        expect(notice).to_contain_text(MOCK_MAJOR_VERSION)
        if MOCK_MAJOR_VERSION == "2.0.0":
            expect(notice).to_contain_text("Upgrade to get new features.")
            expect(notice).to_contain_text("for a limited time.")
        else:
            expect(notice).not_to_contain_text("updates for 1.x")
        expect(notice.locator("a")).to_have_attribute("href", "https://replaycontrol.com/")
        expect(notice.locator("button")).to_have_count(0)
        expect(banner).not_to_contain_text(MOCK_MAJOR_VERSION)
        expect(banner.locator('a[href="/updating"]')).to_be_visible()

    def test_banner_appears_after_check(self, clean_pi, page):
        goto_settings(page)
        click_check(page)

        banner = wait_for_banner(page)
        assert MOCK_BETA_VERSION in banner.text_content()

    def test_banner_appears_from_background_check(self, clean_pi, page):
        goto_settings(page)

        # Wait for background check (up to 70s)
        banner = page.locator(SEL_BANNER)
        expect(banner).to_be_visible(timeout=70000)

    def test_banner_has_all_actions(self, clean_pi, page):
        goto_settings(page)
        click_check(page)
        wait_for_banner(page)

        expect(page.locator("a").filter(has_text="Update Now")).to_be_visible()
        # Default channel is beta, so the changelog shows every entry newer
        # than current (stable + beta) — one "View on GitHub" link per entry,
        # so this must not be a strict-mode (exactly-one) match.
        expect(page.locator(f"{SEL_BANNER} a").filter(has_text="GitHub").first).to_be_visible()
        expect(page.locator(".update-skip-link")).to_be_visible()


class TestSkipVersion:

    def test_skip_hides_banner(self, clean_pi, page):
        goto_settings(page)
        click_check(page)
        banner = wait_for_banner(page)

        # Skip is guarded by a confirmation dialog (an easy mis-tap with no
        # un-skip UI), so clicking the link only opens it.
        page.locator(".update-skip-link").click()
        confirm_in_app_dialog(page, "Skip this version")
        expect(banner).not_to_be_visible(timeout=5000)
        expect(page.locator(".major-upgrade")).to_contain_text(MOCK_MAJOR_VERSION)
        goto_settings(page)
        expect(page.locator(".major-upgrade")).to_contain_text(MOCK_MAJOR_VERSION)
        expect(banner).not_to_be_visible()


class TestChannelSwitch:

    def test_switch_to_stable_shows_stable_update(self, clean_pi, page):
        goto_settings(page)
        click_check(page)
        banner = wait_for_banner(page)
        assert MOCK_BETA_VERSION in banner.text_content()

        page.locator(SEL_CHANNEL_SELECT).last.select_option("stable")

        # Re-check should show stable version
        wait_for_banner_text(page, MOCK_STABLE_VERSION)

    def test_switch_to_beta_shows_higher_version(self, clean_pi, page):
        set_channel("stable")
        goto_settings(page)
        click_check(page)

        wait_for_banner_text(page, MOCK_STABLE_VERSION)

        page.locator(SEL_CHANNEL_SELECT).last.select_option("beta")

        # Re-check should show higher beta version
        wait_for_banner_text(page, MOCK_BETA_VERSION)


class TestCheckButton:

    def test_button_shows_checking_state(self, clean_pi, page):
        goto_settings(page)
        click_check(page)

        # Verify check completes without error (banner appears)
        wait_for_banner(page)

    def test_check_on_stable_shows_stable_update(self, clean_pi, page):
        set_channel("stable")
        goto_settings(page)
        click_check(page)

        banner = wait_for_banner_text(page, MOCK_STABLE_VERSION)
        # Betas are hidden behind a toggle on the stable channel, not absent
        # from the DOM — the toggle's own label ("Show beta releases") always
        # contains the word "beta", so assert the beta *version* is what's
        # actually hidden rather than the substring "beta" anywhere at all.
        assert MOCK_BETA_VERSION not in banner.text_content()


class TestVersionDisplay:

    def test_current_version_shown(self, clean_pi, page):
        version_info = get_pi_version()
        goto_settings(page)

        version_el = page.locator(".update-version")
        expect(version_el).to_be_visible()
        assert version_info["version"] in version_el.text_content()


class TestStableUpdate:

    def test_restart_on_stable_discards_cached_beta(self, clean_pi, page):
        goto_settings(page)
        click_check(page)
        wait_for_banner_text(page, MOCK_BETA_VERSION)

        set_channel("stable")
        goto_settings(page)
        title = page.locator(f"{SEL_BANNER} .update-banner-title")
        expect(title.filter(has_text=MOCK_BETA_VERSION)).to_have_count(0)
        click_check(page)
        wait_for_banner_text(page, MOCK_STABLE_VERSION)


class TestChannelDropdown:

    def test_channel_dropdown_visible(self, clean_pi, page):
        goto_settings(page)

        select = page.locator(SEL_CHANNEL_SELECT)
        expect(select).to_be_visible(timeout=5000)
        options = select.locator("option").all()
        assert len(options) == 2

    def test_channel_switch_triggers_recheck(self, clean_pi, page):
        set_channel("stable")
        goto_settings(page)

        page.locator(SEL_CHANNEL_SELECT).select_option("beta")

        # Banner should appear or refresh after the channel change.
        wait_for_banner_text(page, MOCK_BETA_VERSION)
