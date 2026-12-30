"""Featured cards use the connected RePlayOS service for save slots."""

import pytest
from playwright.sync_api import expect

from conftest import CONTAINER, goto_hydrated, open_authenticated


@pytest.mark.parametrize("route", ["/", "/favorites"])
def test_featured_saves_fit_mobile_card(page, route, connected_replayos):
    if CONTAINER:
        open_authenticated(page, "/")
    page.set_viewport_size({"width": 390, "height": 844})
    with page.expect_response(lambda r: r.request.resource_type == "document") as document:
        goto_hydrated(page, route, timeout=60000)
    card = page.locator(".featured-game").first
    if not CONTAINER and not card.count():
        pytest.skip("Requires a recent game or favourite")
    slots = card.locator(".resume-slot")
    rendered = document.value.text().count('class="resume-slot"')
    if not CONTAINER and not rendered and not slots.count():
        pytest.skip("Requires RePlayOS with saves for the featured game")
    assert 1 <= rendered <= 3
    expect(slots).to_have_count(rendered)
    expect(slots.first).to_be_visible()
    timestamps = slots.locator("img").evaluate_all(
        'images => images.map(img => Number(new URL(img.src).searchParams.get("modified")))'
    )
    if CONTAINER:
        assert timestamps == [1700000004, 1700000003, 1700000002]
        expect(card.locator(".game-action-launch")).to_be_visible()
    assert all(timestamps)
    assert timestamps == sorted(timestamps, reverse=True)
    for width in (320, 390, 425, 480, 540, 700):
        page.set_viewport_size({"width": width, "height": 844})
        expect(slots.first).to_be_visible()
        expect(card.locator(".launch-label")).to_be_hidden()
        launch = card.locator(".game-action-launch")
        if launch.count():
            expect(launch).to_be_visible()
            edges = card.locator(".featured-actions button:visible").evaluate_all(
                """buttons => buttons.map(button => {
                    const style = getComputedStyle(button);
                    return [style.border, style.borderRadius, style.backgroundClip];
                })"""
            )
            assert all(edge == edges[0] for edge in edges)
            button = launch.bounding_box()
            assert 44 <= button["height"] <= 48
            assert abs(button["width"] - button["height"] * 4 / 3) <= 1
            for slot in card.locator(".resume-slot:visible").all():
                box = slot.bounding_box()
                assert abs(box["width"] - button["width"]) <= 1
                assert abs(box["height"] - button["height"]) <= 1
                assert abs(box["y"] - button["y"]) <= 1
        height = card.bounding_box()["height"]
        hide = page.add_style_tag(content=".featured-game .resume-slot {display:none}")
        try:
            assert height <= card.bounding_box()["height"] + 3
        finally:
            hide.evaluate("style => style.remove()")
