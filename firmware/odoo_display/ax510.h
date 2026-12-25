#pragma once
#include <stdint.h>

// The AX510 only steps forward through its modes (Fast, 2, 3, 4, Off), one step per
// low-high-neutral pulse. Reaching Off passes through modes 2 to 4 as a short flicker.
// Some lights of this kind ignore 40 ms pulse phases, so each phase lasts 160 ms, which
// the AX510 also follows.
class Ax510 {
  enum class Phase { Neutral, Low, High };
  uint8_t mode = 0;
  Phase phase = Phase::Neutral;
  uint32_t changedAt = 0;
  uint32_t waitMs = 0;

public:
  static constexpr uint32_t HoldMs = 160; // eight 50 Hz PWM frames per pulse phase
  // A freshly powered light ignores steps until it has started, so a cold start holds
  // neutral this long before the first step.
  static constexpr uint32_t SettleMs = 1500;
  static constexpr uint8_t Fast = 1;
  static constexpr uint8_t Off = 5;
  static constexpr uint16_t NeutralUs = 1500;

  void start(uint8_t initialMode, uint32_t now, uint32_t firstStepAfterMs = HoldMs) {
    mode = initialMode;
    phase = Phase::Neutral;
    changedAt = now;
    waitMs = firstStepAfterMs;
  }

  // A reset while the high pulse was being sent makes the mode ambiguous.
  uint8_t restartMode() const { return phase == Phase::High ? 0 : mode; }

  // Zero means keep transmitting the current pulse.
  uint16_t update(bool on, uint32_t now) {
    if (uint32_t(now - changedAt) < waitMs) return 0;
    switch (phase) {
      case Phase::Neutral:
        if (mode == (on ? Fast : Off)) return 0;
        changedAt = now;
        waitMs = HoldMs;
        phase = Phase::Low;
        return 1000;
      case Phase::Low:
        changedAt = now;
        phase = Phase::High;
        return 2000;
      case Phase::High:
        changedAt = now;
        phase = Phase::Neutral;
        mode = mode == Off ? Fast : mode + 1;
        return NeutralUs;
    }
    return 0;
  }
};
