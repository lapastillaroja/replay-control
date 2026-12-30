"""
Tests for Phase 1: Update check + notification.

Verifies the update banner, check button, channel switching,
and skip functionality on the Settings page.
"""

import os

import pytest
from playwright.sync_api import expect

from conftest import (
    MOCK_BETA_VERSION,
    MOCK_STABLE_VERSION,
    SEL_BANNER,
    SEL_BETA,
    click_check,
    confirm_in_app_dialog,
    exec_cmd,
    get_pi_version,
    goto_settings,
    set_channel,
    wait_for_banner,
    wait_for_banner_text,
)


class TestUpdateBanner:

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
        goto_settings(page)
        expect(banner).not_to_be_visible()


class TestChannelSwitch:

    def test_switch_to_stable_shows_stable_update(self, clean_pi, page):
        goto_settings(page)
        click_check(page)
        banner = wait_for_banner(page)
        assert MOCK_BETA_VERSION in banner.text_content()

        page.locator(SEL_BETA).last.uncheck()

        # Re-check should show stable version
        wait_for_banner_text(page, MOCK_STABLE_VERSION)

    def test_switch_to_beta_shows_higher_version(self, clean_pi, page):
        set_channel("stable")
        goto_settings(page)
        click_check(page)

        wait_for_banner_text(page, MOCK_STABLE_VERSION)

        page.locator(SEL_BETA).last.check()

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


class TestUpdatePreferences:

    def test_independent_update_options(self, clean_pi, page):
        goto_settings(page)
        expect(page.locator(SEL_BETA)).to_be_checked()
        expect(page.locator(".update-early")).to_be_disabled()
        expect(page.locator(SEL_BANNER)).not_to_contain_text("9.8.")

    @pytest.mark.skipif(os.getenv("BUILD_PROFILE") != "debug", reason="Uses development Insider access")
    def test_early_access_and_beta_are_independent(self, clean_pi, page):
        exec_cmd("echo 'export REPLAY_CONTROL_DEV_ROOT=/tmp/rc-dev' >> /etc/default/replay-control")
        try:
            set_channel("stable")
            goto_settings(page)
            page.locator(".update-early").check()
            wait_for_banner_text(page, "9.8.0")
            page.locator(SEL_BETA).check()
            wait_for_banner_text(page, "9.8.1-beta.1")
            expect(page.locator(SEL_BANNER)).not_to_contain_text("9.8.2")
        finally:
            exec_cmd("sed -i '/REPLAY_CONTROL_DEV_ROOT/d' /etc/default/replay-control")
        set_channel("insiders-beta")
        goto_settings(page)
        expect(page.locator(".update-early")).to_be_disabled()
        wait_for_banner_text(page, MOCK_BETA_VERSION)

    def test_channel_switch_triggers_recheck(self, clean_pi, page):
        set_channel("stable")
        goto_settings(page)

        click_check(page)
        page.locator(SEL_BETA).check()

        # Banner should appear or refresh after the channel change.
        wait_for_banner_text(page, MOCK_BETA_VERSION)
