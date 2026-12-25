#pragma once
#include <stdint.h>

// One switch: a hold arms a prompt; at the prompt a press confirms as soon as it lands.
// The prompt cancels itself on a timeout, so the switch never cancels. A press released
// before HoldMs without a prompt is a tap; it can only be told apart from a hold at release.
class Button {
public:
  static constexpr uint32_t DebounceMs = 30;
  static constexpr uint32_t HoldMs = 800;
  enum Event { None, Arm, Confirm, Tap };

  void reset(uint32_t now) {
    *this = Button();
    changedAt = now;
  }

  Event update(bool pressed, bool canArm, uint32_t prompt, uint32_t now) {
    if (pressed != raw) {
      raw = pressed;
      changedAt = now;
    }
    if (down != raw && now - changedAt >= DebounceMs) {
      down = raw;
      if (down) {
        pressedAt = changedAt;
        consumed = false;
        // A press that starts on a prompt confirms it and does nothing more.
        if (prompt) {
          consumed = true;
          return Confirm;
        }
      } else if (blocked) {
        blocked = false;
      } else if (!consumed) {
        consumed = true;
        if (changedAt - pressedAt < HoldMs) return Tap;
        if (canArm) return Arm;
      }
    }
    if (!blocked && down && raw && !consumed && now - pressedAt >= HoldMs) {
      consumed = true;
      if (canArm) return Arm;
    }
    return None;
  }

  // Milliseconds the current hold has run toward arming; 0 when holding would do nothing.
  uint32_t holding(bool canArm, uint32_t now) const {
    if (blocked || !down || consumed || !canArm) return 0;
    const uint32_t elapsed = now - pressedAt;
    return elapsed < HoldMs ? elapsed : HoldMs;
  }

private:
  bool raw = true;
  bool down = true;
  bool blocked = true;
  bool consumed = false;
  uint32_t changedAt = 0;
  uint32_t pressedAt = 0;
};

// An unanswered prompt cancels after TimeoutMs; the top bar drains over that time.
class PromptTimeout {
public:
  static constexpr uint32_t TimeoutMs = 2000;

  // True once, when the current prompt has waited TimeoutMs without a confirm.
  bool update(uint32_t prompt, uint32_t now) {
    if (prompt != current) {
      current = prompt;
      shownAt = now;
      settled = false;
    }
    if (!current || settled || now - shownAt < TimeoutMs) return false;
    settled = true;
    return true;
  }

  // A confirmed prompt stays on screen until wterm answers, without a countdown.
  void settle() { settled = true; }

  uint32_t left(uint32_t now) const {
    if (!current || settled) return 0;
    const uint32_t elapsed = now - shownAt;
    return elapsed < TimeoutMs ? TimeoutMs - elapsed : 0;
  }

private:
  uint32_t current = 0;
  uint32_t shownAt = 0;
  bool settled = false;
};
