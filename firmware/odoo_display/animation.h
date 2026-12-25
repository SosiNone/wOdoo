#pragma once
#include "protocol.h"
#include "cat_reactions.h"

// Pure timing/state logic shared with the native firmware checks.
class CatAnimation {
public:
  // One tap in RareOdds plays a rare reaction, when the pose has one.
  static constexpr uint32_t RareOdds = 20;

private:
  // Matches the pose numbers in cat_reactions.h.
  enum class Pose : uint8_t { Working, Thinking, Sleeping, Hidden };

  Pose pose = Pose::Sleeping; // The board starts offline.
  uint32_t lastStep = 0;
  uint8_t step = 0;
  bool running = false;
  bool playing = false;
  uint8_t reaction = 0;
  uint8_t reactionStep = 0;
  uint8_t lastReaction = CAT_REACTION_COUNT;
  uint32_t reactionAt = 0;

  struct Pool {
    const uint8_t *common;
    uint8_t commonCount;
    const uint8_t *rare;
    uint8_t rareCount;
  };

  static Pool pool(Pose pose) {
    static constexpr uint8_t working[] = {
      CatReactionBoop, CatReactionPatWorking, CatReactionFrenzy, CatReactionButterflyWorking
    };
    static constexpr uint8_t workingRare[] = {CatReactionMouseWorking, CatReactionConfettiWorking};
    static constexpr uint8_t thinking[] = {
      CatReactionIdea, CatReactionHeartBubble, CatReactionPurr, CatReactionPatThinking, CatReactionButterflyThinking
    };
    static constexpr uint8_t thinkingRare[] = {CatReactionConfettiThinking};
    static constexpr uint8_t sleeping[] = {CatReactionDream, CatReactionSleepyEye};
    static constexpr uint8_t sleepingRare[] = {CatReactionMouseSleeping};
    switch (pose) {
      case Pose::Working: return {working, sizeof(working), workingRare, sizeof(workingRare)};
      case Pose::Thinking: return {thinking, sizeof(thinking), thinkingRare, sizeof(thinkingRare)};
      case Pose::Sleeping: return {sleeping, sizeof(sleeping), sleepingRare, sizeof(sleepingRare)};
      default: return {nullptr, 0, nullptr, 0};
    }
  }

  static Pose selectPose(const Reading &reading, bool offline) {
    if (offline) return Pose::Sleeping;
    if (reading.pc == Reading::PcActive) return Pose::Working;
    if (reading.pc == Reading::PcIdle) return Pose::Thinking;
    // When PC activity is unavailable, fall back to Odoo attendance.
    if (reading.quality == Reading::Unavailable || reading.attendance == Reading::Unknown) return Pose::Hidden;
    return reading.attendance == Reading::In ? Pose::Working : Pose::Sleeping;
  }

public:
  bool update(uint32_t now, const Reading &reading, bool offline) {
    Pose next = selectPose(reading, offline);
    bool redraw = false;
    if (playing) {
      const CatReaction &played = CAT_REACTIONS[reaction];
      const uint32_t at = uint32_t(now - reactionAt) / played.tickMs;
      if (next == Pose::Hidden || at >= played.steps) {
        playing = false;
        redraw = true;
      } else {
        // The pose waits for the reaction: lifting a hand to tap often turns typing into thinking.
        next = pose;
        if (at != reactionStep) {
          reactionStep = uint8_t(at);
          redraw = true;
        }
      }
    }
    if (next != pose) {
      pose = next;
      step = 0;
      running = false;
      redraw = true;
    }
    // Stale readings freeze the online pose. Offline, the cat keeps breathing.
    if (!visible() || (!offline && reading.quality == Reading::Stale)) {
      running = false;
      return redraw;
    }
    if (!running) {
      lastStep = now;
      running = true;
      return redraw;
    }
    const uint32_t interval = pose == Pose::Working ? 200 : 400;
    const uint32_t elapsed = uint32_t(now - lastStep);
    if (elapsed < interval) return redraw;
    const uint32_t count = elapsed / interval;
    step = uint8_t((step + count) % 12);
    lastStep += count * interval;
    return true;
  }

  // Starts a reaction suited to the pose, never the one that played last. roll is any random number.
  bool tap(uint32_t now, uint32_t roll) {
    const Pool choices = pool(pose);
    if (!choices.commonCount) return false;
    const bool rare = choices.rareCount && roll % RareOdds == 0;
    const uint32_t index = roll / RareOdds;
    uint8_t pick = rare ? choices.rare[index % choices.rareCount] : choices.common[index % choices.commonCount];
    if (pick == lastReaction) pick = choices.common[(index + 1) % choices.commonCount];
    reaction = lastReaction = pick;
    reactionStep = 0;
    reactionAt = now;
    playing = true;
    return true;
  }

  // A prompt or message took the screen; the cat returns without the rest of the reaction.
  void stopReaction() { playing = false; }

  bool visible() const { return pose != Pose::Hidden; }

  uint8_t frame() const {
    static constexpr uint8_t typing[] = {0, 1, 0, 3, 0, 1, 0, 3, 0, 1, 2, 3};
    static constexpr uint8_t resting[] = {0, 0, 1, 1, 0, 0, 3, 3, 0, 0, 2, 0};
    static constexpr uint8_t thinking[] = {0, 0, 1, 1, 2, 2, 3, 3, 3, 3, 2, 1};
    if (pose == Pose::Sleeping) return uint8_t(4 + resting[step]);
    if (pose == Pose::Thinking) return uint8_t(8 + thinking[step]);
    return typing[step];
  }

  // The playing reaction's current step, or nullptr. Its frame may be CAT_BASE_FRAME: use frame().
  const CatStep *scene() const {
    return playing ? &CAT_STEPS[CAT_REACTIONS[reaction].step + reactionStep] : nullptr;
  }
};
