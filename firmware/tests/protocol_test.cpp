#include "../odoo_display/protocol.h"
#include "../odoo_display/animation.h"
#include "../odoo_display/ax510.h"
#include "../odoo_display/button.h"
#include "../odoo_display/cat_frames.h"
#include <assert.h>
#include <initializer_list>

static bool feed(ReadingParser &parser, Reading &reading, const char *text) {
  bool accepted = false;
  while (*text) accepted = parser.push(*text++, reading) || accepted;
  return accepted;
}

#define FRAME "WTERM_ODOO\t3\t0123456789abcdef\t"

// The reaction whose steps the cat is showing, or -1.
static int playing(const CatAnimation &cat) {
  const CatStep *scene = cat.scene();
  if (!scene) return -1;
  for (int id = 0; id < CAT_REACTION_COUNT; ++id) {
    const CatReaction &reaction = CAT_REACTIONS[id];
    if (scene >= CAT_STEPS + reaction.step && scene < CAT_STEPS + reaction.step + reaction.steps) return id;
  }
  return -1;
}

// Taps many times in one pose: each pick suits the pose and differs from the one before.
// Returns the set of reactions seen as a bit mask.
static uint32_t tapAll(CatAnimation &cat, uint8_t pose, uint32_t now) {
  uint32_t seen = 0;
  int previous = -1;
  for (uint32_t roll = 0; roll < 400; ++roll) {
    assert(cat.tap(now, roll * 7));
    const int id = playing(cat);
    assert(id >= 0 && CAT_REACTIONS[id].pose == pose && id != previous);
    seen |= 1u << id;
    previous = id;
  }
  return seen;
}

int main() {
  ReadingParser parser;
  Reading reading;
  assert(!feed(parser, reading, FRAME "live\tok\tin\t"));
  assert(feed(parser, reading, "384\t0\tready\t0\t-\n"));
  assert(!reading.mock && reading.quality == Reading::Ok && reading.attendance == Reading::In && reading.minutes == 384);
  assert(feed(parser, reading, FRAME "mock\tstale\tout\t600000\t0\tidle\t0\t-\n"));
  assert(reading.mock && reading.quality == Reading::Stale && reading.attendance == Reading::Out && reading.minutes == 600000);
  for (const char *bad : {
    "WTERM_ODOO\t1\tlive\tok\tin\t384\n",
    FRAME "live\tok\tin\t384\t0\tready\t0\t-\textra\n",
    FRAME "live\tok\tin\t600001\t0\tready\t0\t-\n",
    FRAME "live\tok\tin\t4294967296\t0\tready\t0\t-\n",
    FRAME "live\tok\tin\t-1\t0\tready\t0\t-\n",
    FRAME "live\tok\tin\t\t0\tready\t0\t-\n",
    FRAME "live\tok\t-\t384\t0\tready\t0\t-\n",
    FRAME "live\tunavailable\tin\t384\t0\tidle\t0\t-\n",
    FRAME "live\tstale\tout\t384x\t0\tidle\t0\t-\n",
    FRAME "wifi\tok\tin\t384\t0\tready\t0\t-\n",
    FRAME "live\tbogus\tin\t384\t0\tready\t0\t-\n",
    FRAME "live\tok\tin\t384\t0\tbogus\t0\t-\n",
    FRAME "live\tok\tin\t384\t0\task-in\t1\t-\n",
    FRAME "live\tok\tin\t384\t0\task-out\t0\t-\n",
    FRAME "live\tok\tin\t384\t0\tready\t1\t-\n",
    "\n", "noise\n"
  }) {
    assert(!feed(parser, reading, bad));
    assert(reading.mock && reading.minutes == 600000);
  }
  for (int i = 0; i < 200; ++i) assert(!parser.push('x', reading));
  assert(!feed(parser, reading, FRAME "live\tok\tin\t384\t0\tready\t0\t-\n"));
  assert(feed(parser, reading, FRAME "live\tunavailable\t-\t-\t0\tidle\t0\t-\n"));
  assert(!reading.mock && reading.quality == Reading::Unavailable);
  assert(!feed(parser, reading, "partial\0"));
  assert(feed(parser, reading, "\n" FRAME "live\tok\tout\t0\t1\tready\t0\t-\n"));
  assert(reading.attendance == Reading::Out && reading.minutes == 0);
  assert(reading.warning(false) && !reading.warning(true));
  assert(feed(parser, reading, FRAME "mock\tok\tout\t0\t1\tready\t0\t-\n"));
  assert(reading.warning(false) && !reading.warning(true));
  assert(feed(parser, reading, FRAME "mock\tok\tout\t0\t0\tready\t0\t-\n"));
  assert(!reading.warning(false));
  assert(feed(parser, reading, FRAME "mock\tstale\tout\t0\t1\tidle\t0\t-\n"));
  assert(!reading.warning(false));
  assert(feed(parser, reading, FRAME "mock\tok\tin\t0\t1\tready\t0\t-\n"));
  assert(!reading.warning(false));
  assert(feed(parser, reading, FRAME "mock\tok\tout\t384\t0\task-in\t17\t-\n"));
  assert(reading.phase == Phase::AskIn && reading.prompt == 17 && !reading.canArm());
  assert(reading.pc == Reading::PcUnknown);
  assert(!feed(parser, reading, FRAME "mock\tok\tout\t384\t0\tlocked\t17\tidle\n"));
  assert(feed(parser, reading, FRAME "mock\tok\tout\t384\t0\tlocked\t0\tidle\n"));
  assert(reading.phase == Phase::Locked && reading.prompt == 0 && !reading.canArm());
  assert(feed(parser, reading, FRAME "live\tok\tout\t384\t0\tready\t0\tactive\n"));
  assert(reading.pc == Reading::PcActive && reading.canArm());
  assert(feed(parser, reading, FRAME "live\tok\tin\t384\t0\tready\t0\tidle\n"));
  assert(reading.pc == Reading::PcIdle);
  assert(!feed(parser, reading, FRAME "live\tok\tin\t384\t0\tready\t0\tbusy\n"));
  assert(!feed(parser, reading, FRAME "live\tok\tin\t384\t0\tready\t0\n")); // v2 length
  assert(feed(parser, reading, FRAME "mock\tok\tout\t384\t0\task-in\t17\t-\n"));
  assert(!parser.push('\0', reading));
  assert(!feed(parser, reading, FRAME "live\tok\tin\t384\t0\tready\t0\t-\n"));

  Button button;
  assert(button.update(true, true, 0, 900) == Button::None); // Held at boot.
  assert(button.holding(true, 950) == 0);
  assert(button.update(false, true, 0, 1000) == Button::None);
  assert(button.update(false, true, 0, 1030) == Button::None);
  assert(button.update(true, true, 0, 1100) == Button::None);
  assert(button.update(false, true, 0, 1110) == Button::None); // Bounce.
  assert(button.update(true, true, 0, 1200) == Button::None);
  assert(button.update(true, true, 0, 1230) == Button::None);
  assert(button.holding(true, 1600) == 400);
  assert(button.holding(false, 1600) == 0); // Nothing to arm, so no hold bar.
  assert(button.update(true, true, 0, 1999) == Button::None);
  assert(button.update(true, true, 0, 2000) == Button::Arm);
  assert(button.holding(true, 2000) == 0);
  assert(button.update(true, false, 17, 2010) == Button::None);
  assert(button.update(true, false, 17, 3000) == Button::None); // Still the arming hold.
  assert(button.update(false, false, 17, 3100) == Button::None);
  assert(button.update(false, false, 17, 3130) == Button::None); // Same release.
  // A press confirms the prompt as soon as it settles, before release.
  assert(button.update(true, false, 17, 3200) == Button::None);
  assert(button.update(true, false, 17, 3230) == Button::Confirm);
  assert(button.holding(false, 3300) == 0);
  // Holding on past a confirm does nothing, and neither does its release.
  assert(button.update(true, false, 17, 4500) == Button::None);
  assert(button.update(false, true, 0, 4600) == Button::None);
  assert(button.update(false, true, 0, 4630) == Button::None);
  // A hold with nothing to arm does nothing, and neither does its release.
  assert(button.update(true, false, 0, 5000) == Button::None);
  assert(button.update(true, false, 0, 5030) == Button::None);
  assert(button.update(true, false, 0, 6000) == Button::None);
  assert(button.update(false, false, 0, 6100) == Button::None);
  assert(button.update(false, false, 0, 6130) == Button::None);
  // A short press without a prompt taps on release, whether or not it could arm.
  assert(button.update(true, true, 0, 8200) == Button::None);
  assert(button.update(true, true, 0, 8230) == Button::None);
  assert(button.update(false, true, 0, 8250) == Button::None);
  assert(button.update(false, true, 0, 8280) == Button::Tap);
  button.reset(8400);
  assert(button.update(true, false, 18, 8500) == Button::None);
  assert(button.update(false, false, 18, 8600) == Button::None);
  assert(button.update(false, false, 18, 8630) == Button::None); // Reconnect.
  assert(button.update(true, true, 0, 9000) == Button::None);
  assert(button.update(true, true, 0, 9030) == Button::None);
  assert(button.update(false, true, 0, 9900) == Button::None);
  assert(button.update(false, true, 0, 9930) == Button::Arm); // Hold first seen at release.
  assert(button.update(true, false, 0, 10000) == Button::None);
  assert(button.update(true, false, 0, 10030) == Button::None);
  assert(button.update(false, false, 0, 10799) == Button::None);
  assert(button.update(false, false, 0, 10829) == Button::Tap); // 799 ms is still a tap.

  PromptTimeout timeout;
  assert(!timeout.update(0, 100) && timeout.left(100) == 0);
  assert(!timeout.update(17, 1000) && timeout.left(1000) == 2000);
  assert(!timeout.update(17, 2999) && timeout.left(2500) == 500);
  assert(timeout.update(17, 3000) && timeout.left(3000) == 0);
  assert(!timeout.update(17, 9000)); // Cancels once.
  assert(!timeout.update(18, 10000) && timeout.left(10500) == 1500);
  timeout.settle();
  assert(!timeout.update(18, 20000) && timeout.left(20000) == 0); // Confirmed.
  assert(!timeout.update(0, 21000) && !timeout.update(19, 22000));
  assert(timeout.update(19, 24000));

  Ax510 beacon;
  constexpr uint32_t H = Ax510::HoldMs;
  beacon.start(Ax510::Fast, 0);
  assert(beacon.update(false, H - 1) == 0);
  uint32_t now = H;
  for (uint8_t mode = 2; mode <= Ax510::Off; ++mode) {
    assert(beacon.update(false, now) == 1000);
    assert(beacon.restartMode() == mode - 1);
    assert(beacon.update(false, now + H) == 2000);
    assert(beacon.restartMode() == 0);
    assert(beacon.update(false, now + 2 * H) == Ax510::NeutralUs);
    assert(beacon.restartMode() == mode);
    now += 3 * H;
  }
  assert(beacon.update(false, now) == 0);
  assert(beacon.update(true, now) == 1000);
  assert(beacon.update(true, now + H) == 2000);
  assert(beacon.update(true, now + 2 * H) == Ax510::NeutralUs);
  assert(beacon.restartMode() == Ax510::Fast);
  assert(beacon.update(true, now + 3 * H) == 0);

  now = UINT32_MAX - H / 2; // Steps keep their timing across the millis() rollover.
  beacon.start(Ax510::Off, now);
  assert(beacon.update(true, now + H - 1) == 0);
  assert(beacon.update(true, now + H) == 1000);
  assert(beacon.update(false, now + 2 * H) == 2000);
  assert(beacon.update(false, now + 3 * H) == Ax510::NeutralUs);
  assert(beacon.restartMode() == Ax510::Fast);
  assert(beacon.update(false, now + 4 * H) == 1000); // Finish the pulse, then head to Off.

  constexpr uint32_t S = Ax510::SettleMs; // A cold start waits for the light to start.
  beacon.start(Ax510::Fast, 0, S);
  assert(beacon.update(false, H) == 0 && beacon.update(false, S - 1) == 0);
  assert(beacon.update(false, S) == 1000);
  assert(beacon.update(false, S + H - 1) == 0);
  assert(beacon.update(false, S + H) == 2000);
  assert(beacon.update(false, S + 2 * H) == Ax510::NeutralUs);
  assert(beacon.update(false, S + 3 * H) == 1000);

  static_assert(CAT_WIDTH == 64 && CAT_HEIGHT == 64, "Cat must fill the display height");
  static_assert(sizeof(CAT_FRAMES) == 12 * 64 * 64 / 8, "Expected twelve packed monochrome frames");
  for (const auto &frame : CAT_FRAMES) {
    unsigned pixels = 0;
    for (uint8_t byte : frame) pixels |= byte;
    assert(pixels != 0);
  }
  Reading live;
  live.quality = Reading::Ok;
  live.attendance = Reading::In;
  CatAnimation cat;
  assert(cat.update(1000, live, false) && cat.frame() == 0);
  assert(!cat.update(1199, live, false));
  assert(cat.update(1200, live, false) && cat.frame() == 1);
  // An identical heartbeat does not reset the active pose or timer.
  assert(!cat.update(1250, live, false) && cat.frame() == 1);
  assert(cat.update(1400, live, false) && cat.frame() == 0);
  assert(cat.update(6000, live, false) && cat.frame() == 1);
  live.quality = Reading::Stale;
  assert(!cat.update(6001, live, false) && cat.frame() == 1);
  assert(!cat.update(16000, live, false) && cat.frame() == 1);
  live.quality = Reading::Ok;
  assert(!cat.update(17000, live, false));
  assert(!cat.update(17199, live, false));
  assert(cat.update(17200, live, false) && cat.frame() == 0);
  live.attendance = Reading::Out;
  assert(cat.update(18000, live, false) && cat.frame() == 4);
  assert(!cat.update(18399, live, false));
  assert(cat.update(18400, live, false) && cat.frame() == 4);
  assert(cat.update(18800, live, false) && cat.frame() == 5);
  live.quality = Reading::Unavailable;
  assert(cat.update(18900, live, false) && !cat.visible());
  assert(!cat.update(30000, live, false) && !cat.visible());

  CatAnimation rollover;
  live.quality = Reading::Ok;
  live.attendance = Reading::In;
  assert(rollover.update(UINT32_MAX - 100, live, false));
  assert(!rollover.update(98, live, false));
  assert(rollover.update(99, live, false) && rollover.frame() == 1);
  assert(rollover.update(299, live, false) && rollover.frame() == 0);
  CatAnimation initiallyStale;
  live.attendance = Reading::Out;
  live.quality = Reading::Stale;
  assert(!initiallyStale.update(0, live, false) && initiallyStale.frame() == 4);
  assert(!initiallyStale.update(5000, live, false) && initiallyStale.frame() == 4);
  live.attendance = Reading::In;
  assert(initiallyStale.update(5001, live, false) && initiallyStale.frame() == 0);
  assert(!initiallyStale.update(10000, live, false) && initiallyStale.frame() == 0);

  CatAnimation byActivity;
  assert(byActivity.visible() && byActivity.frame() == 4); // Offline at boot.
  assert(feed(parser, live, FRAME "live\tok\tout\t0\t0\tready\t0\tactive\n"));
  assert(byActivity.update(100, live, false) && byActivity.frame() == 0);
  assert(feed(parser, live, FRAME "live\tok\tin\t0\t0\tready\t0\tidle\n"));
  assert(byActivity.update(200, live, false) && byActivity.frame() == 8);
  assert(byActivity.update(1000, live, false) && byActivity.frame() == 9);
  assert(byActivity.update(1800, live, false) && byActivity.frame() == 10);
  assert(byActivity.update(2600, live, false) && byActivity.frame() == 11);
  live.quality = Reading::Stale;
  assert(!byActivity.update(4000, live, false) && byActivity.frame() == 11);
  assert(byActivity.update(19000, live, true) && byActivity.frame() == 4);
  assert(byActivity.update(19800, live, true) && byActivity.frame() == 5);
  assert(byActivity.update(20000, live, false) && byActivity.frame() == 8); // Reconnect while idle.
  assert(feed(parser, live, FRAME "live\tok\tin\t0\t0\tready\t0\tactive\n"));
  assert(byActivity.update(21000, live, false) && byActivity.frame() == 0);
  assert(byActivity.update(36000, live, true) && byActivity.frame() == 4);

  // Without Odoo, PC activity alone still animates the cat; without either, no cat.
  CatAnimation noOdoo;
  live.quality = Reading::Unavailable;
  live.attendance = Reading::Unknown;
  live.pc = Reading::PcActive;
  assert(noOdoo.update(0, live, false) && noOdoo.frame() == 0);
  assert(noOdoo.update(200, live, false) && noOdoo.frame() == 1);
  live.pc = Reading::PcIdle;
  assert(noOdoo.update(300, live, false) && noOdoo.frame() == 8);
  live.pc = Reading::PcUnknown;
  live.attendance = Reading::In;
  assert(noOdoo.update(1000, live, false) && !noOdoo.visible());

  // The generated reaction tables index each other consistently. Ticks of 50 ms or more leave
  // time for the roughly 25 ms full OLED refresh each step costs.
  uint16_t nextStep = 0;
  for (const CatReaction &reaction : CAT_REACTIONS) {
    assert(reaction.step == nextStep && reaction.steps && reaction.tickMs >= 50 && reaction.pose <= 2);
    nextStep = uint16_t(nextStep + reaction.steps);
  }
  assert(size_t(nextStep) == sizeof(CAT_STEPS) / sizeof(*CAT_STEPS));
  uint32_t nextMark = 0;
  for (const CatStep &scene : CAT_STEPS) {
    assert(scene.frame == CAT_BASE_FRAME || scene.frame < 12);
    assert(scene.mark == nextMark && scene.split < CAT_HEIGHT);
    nextMark += scene.marks;
  }
  assert(nextMark == sizeof(CAT_MARKS) / sizeof(*CAT_MARKS));
  for (const CatMark &mark : CAT_MARKS) assert(size_t(mark.sprite) < sizeof(CAT_SPRITES) / sizeof(*CAT_SPRITES));
  for (const CatSprite &sprite : CAT_SPRITES) {
    const unsigned bytes = (sprite.width + 7u) / 8u * sprite.height;
    assert(sprite.ink != CAT_NO_BITS && unsigned(sprite.ink) + bytes <= sizeof(CAT_SPRITE_BITS));
    assert(sprite.mask == CAT_NO_BITS || unsigned(sprite.mask) + bytes <= sizeof(CAT_SPRITE_BITS));
  }

  // Taps pick by pose, never repeat, and together reach every reaction.
  Reading typing;
  typing.quality = Reading::Ok;
  typing.attendance = Reading::In;
  typing.pc = Reading::PcActive;
  Reading idle = typing;
  idle.pc = Reading::PcIdle;
  CatAnimation shuffled;
  assert(shuffled.update(0, typing, false));
  uint32_t seen = tapAll(shuffled, 0, 0);
  assert(shuffled.update(10000, idle, false) && !shuffled.scene() && shuffled.frame() == 8);
  seen |= tapAll(shuffled, 1, 10000);
  assert(shuffled.update(20000, idle, true) && !shuffled.scene() && shuffled.frame() == 4);
  seen |= tapAll(shuffled, 2, 20000); // Offline, the sleeping cat still reacts.
  assert(seen == (1u << CAT_REACTION_COUNT) - 1);

  // A roll divisible by RareOdds picks a rare reaction; a repeat moves on to the next common one.
  CatAnimation picks;
  assert(picks.update(0, typing, false));
  assert(picks.tap(0, 1) && playing(picks) == CatReactionBoop);
  assert(picks.tap(0, 1) && playing(picks) == CatReactionPatWorking);
  assert(picks.tap(0, CatAnimation::RareOdds) && playing(picks) == CatReactionConfettiWorking);
  assert(picks.tap(0, CatAnimation::RareOdds) && playing(picks) == CatReactionFrenzy);
  assert(picks.tap(0, 0) && playing(picks) == CatReactionMouseWorking);

  // Steps follow the reaction's tick; the pose waits until the reaction ends.
  const CatStep *boop = CAT_STEPS + CAT_REACTIONS[CatReactionBoop].step;
  CatAnimation timed;
  assert(timed.update(1000, typing, false));
  assert(timed.tap(1000, 1) && timed.scene() == boop);
  assert(!timed.update(1099, typing, false));
  assert(timed.update(1100, typing, false) && timed.scene() == boop + 1);
  assert(!timed.update(1150, idle, false) && timed.frame() == 0 && timed.scene() == boop + 1);
  assert(timed.update(1200, idle, false) && timed.frame() == 1 && timed.scene() == boop + 2);
  live = typing;
  live.quality = Reading::Stale; // A stale reading freezes the pose, not the reaction.
  assert(timed.update(1300, live, false) && timed.scene() == boop + 3);
  assert(timed.update(1999, idle, false) && timed.scene() == boop + 9);
  assert(timed.update(2000, idle, false) && !timed.scene() && timed.frame() == 8);
  // Losing the cat ends the reaction, and a tap without a cat does nothing.
  assert(timed.tap(2100, 1) && playing(timed) == CatReactionIdea);
  Reading nothing;
  assert(timed.update(2150, nothing, false) && !timed.visible() && !timed.scene());
  assert(!timed.tap(2200, 1) && !timed.scene());
  // A prompt or message taking the screen stops the reaction.
  assert(timed.update(2300, idle, false) && timed.tap(2300, 1) && timed.scene());
  timed.stopReaction();
  assert(!timed.scene());

  CatAnimation wrapped; // Reactions keep their timing across the millis() rollover.
  assert(wrapped.update(UINT32_MAX - 50, typing, false));
  assert(wrapped.tap(UINT32_MAX - 50, 1) && wrapped.scene() == boop);
  assert(wrapped.update(49, typing, false) && wrapped.scene() == boop + 1);
}
