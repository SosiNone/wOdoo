#pragma once
#include <stdint.h>
#include <stddef.h>
#include <string.h>

enum class Phase {
  Idle, Ready, AskIn, AskOut, Gps, Saving, DoneIn, DoneOut, Changed, Unverified, Locked
};

// Fixed fields only; no user text, heap allocation, or JSON dependency.
struct Reading {
  bool mock = false;
  enum Quality { Ok, Stale, Unavailable } quality = Unavailable;
  enum Attendance { In, Out, Unknown } attendance = Unknown;
  uint32_t minutes = 0;
  char session[17] = {};
  bool alarm = false;
  Phase phase = Phase::Idle;
  uint32_t prompt = 0;
  // wterm's PC activity. Unknown when PC activity is off or unavailable in wterm.
  enum Pc { PcUnknown, PcActive, PcIdle } pc = PcUnknown;

  bool warning(bool offline) const {
    return !offline && alarm && quality == Ok && attendance == Out;
  }

  bool canArm() const {
    return phase == Phase::Ready || phase == Phase::DoneIn || phase == Phase::DoneOut
           || phase == Phase::Changed || phase == Phase::Unverified;
  }
};

inline bool readNumber(const char *text, uint32_t &value) {
  if (!*text) return false;
  for (const char *p = text; *p; ++p) {
    if (*p < '0' || *p > '9') return false;
    const uint32_t digit = *p - '0';
    if (value > (UINT32_MAX - digit) / 10) return false;
    value = value * 10 + digit;
  }
  return true;
}

inline bool parseReading(char *line, Reading &reading) {
  constexpr size_t fieldCount = 11;
  char *fields[fieldCount];
  size_t count = 0;
  fields[count++] = line;
  for (char *p = line; *p; ++p) {
    if (*p == '\t') {
      if (count == fieldCount) return false;
      *p = '\0';
      fields[count++] = p + 1;
    }
  }
  if (count != fieldCount || strcmp(fields[0], "WTERM_ODOO") || strcmp(fields[1], "3")) return false;
  Reading next;
  if (strlen(fields[2]) != 16 || strspn(fields[2], "0123456789abcdef") != 16) return false;
  memcpy(next.session, fields[2], sizeof(next.session));
  if (!strcmp(fields[3], "mock")) next.mock = true;
  else if (strcmp(fields[3], "live")) return false;
  if (!strcmp(fields[4], "ok")) next.quality = Reading::Ok;
  else if (!strcmp(fields[4], "stale")) next.quality = Reading::Stale;
  else if (strcmp(fields[4], "unavailable")) return false;
  if (next.quality == Reading::Unavailable) {
    if (strcmp(fields[5], "-") || strcmp(fields[6], "-")) return false;
  } else {
    if (!strcmp(fields[5], "in")) next.attendance = Reading::In;
    else if (!strcmp(fields[5], "out")) next.attendance = Reading::Out;
    else return false;
    if (!readNumber(fields[6], next.minutes) || next.minutes > 600000) return false;
  }
  if (!strcmp(fields[7], "1")) next.alarm = true;
  else if (strcmp(fields[7], "0")) return false;
  constexpr const char *phases[] = {
    "idle", "ready", "ask-in", "ask-out", "gps", "saving", "done-in", "done-out", "changed", "unverified", "locked"
  };
  size_t phase = 0;
  while (phase < sizeof(phases) / sizeof(*phases) && strcmp(fields[8], phases[phase])) ++phase;
  if (phase == sizeof(phases) / sizeof(*phases) || !readNumber(fields[9], next.prompt)) return false;
  next.phase = static_cast<Phase>(phase);
  if (next.phase == Phase::AskIn || next.phase == Phase::AskOut) {
    if (!next.prompt || next.quality != Reading::Ok
        || next.attendance != (next.phase == Phase::AskIn ? Reading::Out : Reading::In)) return false;
  } else if (next.prompt) {
    return false;
  }
  if (!strcmp(fields[10], "active")) next.pc = Reading::PcActive;
  else if (!strcmp(fields[10], "idle")) next.pc = Reading::PcIdle;
  else if (strcmp(fields[10], "-")) return false;
  reading = next;
  return true;
}

class ReadingParser {
  char line[129];
  size_t length = 0;
  bool discard = false;
public:
  bool push(char byte, Reading &reading) {
    if (byte == '\n') {
      line[length] = '\0';
      const bool valid = !discard && parseReading(line, reading);
      length = 0;
      discard = false;
      return valid;
    }
    if (discard) return false;
    if (length == 128 || (byte != '\t' && (byte < 32 || byte > 126))) {
      discard = true;
      return false;
    }
    line[length++] = byte;
    return false;
  }
};
