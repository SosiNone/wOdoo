#include <Wire.h>
#include <Adafruit_GFX.h>
#include <Adafruit_SSD1306.h>
#include <esp_attr.h>
#include <esp_random.h>
#include <esp_system.h>
#include "protocol.h"
#include "animation.h"
#include "ax510.h"
#include "button.h"
#include "cat_frames.h"
#include "version.h"

constexpr int SDA_PIN = D4;
constexpr int SCL_PIN = D5;
constexpr int BEACON_PIN = D6;
constexpr int BUTTON_PIN = D7;
constexpr int RGB_PIN = D8;
constexpr unsigned BEACON_HZ = 50;
constexpr unsigned BEACON_PWM_BITS = 14;
constexpr uint32_t BEACON_MODE_TAG = 0x41583500;
constexpr uint8_t ADDRESS_OVERRIDE = 0; // 0 probes 0x3C, then 0x3D
constexpr uint8_t ROTATION = 0; // 0 or 2 for landscape
constexpr uint32_t OFFLINE_MS = 15000;
constexpr uint32_t BREATH_MS = 3000; // one slow breath of the red offline LED
constexpr uint8_t LED_MAX = 24; // the onboard LED is bright; keep it a soft glow
constexpr uint8_t HOLD_BAR_STEP = 4; // pixels; each step costs one full OLED refresh

Adafruit_SSD1306 oled(128, 64, &Wire, -1);
ReadingParser parser;
Reading reading;
CatAnimation animation;
Button button;
PromptTimeout promptTimeout;
Ax510 beacon;
RTC_NOINIT_ATTR uint32_t savedBeaconMode;
bool displayReady = false;
bool wasOffline = true;
bool beaconReady = false;
uint32_t lastFrame = 0;
uint32_t cancelledPrompt = 0;
uint8_t holdBar = 0;
uint8_t promptBar = 0;

// Declared before any function: Arduino puts its generated prototypes there.
struct Message {
  const char *headline;
  const char *hint;
};

void centered(const char *text, uint8_t size, int y) {
  oled.setTextSize(size);
  oled.setCursor((128 - int(strlen(text)) * 6 * size) / 2, y);
  oled.print(text);
}

bool writeBeaconPulse(unsigned pulseUs) {
  constexpr unsigned periodUs = 1000000 / BEACON_HZ;
  const unsigned duty = (pulseUs * (1UL << BEACON_PWM_BITS) + periodUs / 2) / periodUs;
  return ledcWrite(BEACON_PIN, duty);
}

void startBeacon() {
  const uint8_t retained = savedBeaconMode & 0xff;
  const bool retainedValid = (savedBeaconMode & 0xffffff00) == BEACON_MODE_TAG
                             && retained >= Ax510::Fast && retained <= Ax510::Off;
  // The PCB cannot read the beacon mode. A cold USB start resets both
  // devices. A warm reset can resume only a completed, retained mode.
  const bool coldStart = esp_reset_reason() == ESP_RST_POWERON;
  const uint8_t initialMode = coldStart ? Ax510::Fast : (retainedValid ? retained : 0);
  if (!initialMode || !ledcAttach(BEACON_PIN, BEACON_HZ, BEACON_PWM_BITS)
      || !writeBeaconPulse(Ax510::NeutralUs)) return;
  beacon.start(initialMode, millis(), coldStart ? Ax510::SettleMs : Ax510::HoldMs);
  savedBeaconMode = BEACON_MODE_TAG | initialMode;
  beaconReady = true;
}

// The AX510 is the only alarm. If its PWM fails, the alarm stays off until USB is reconnected.
void showWarning(bool on, uint32_t now) {
  if (!beaconReady) return;
  const unsigned pulse = beacon.update(on, now);
  if (!pulse) return;
  const uint8_t remembered = beacon.restartMode();
  if (!remembered) savedBeaconMode = 0;
  if (writeBeaconPulse(pulse)) {
    if (remembered) savedBeaconMode = BEACON_MODE_TAG | remembered;
    return;
  }
  ledcDetach(BEACON_PIN);
  pinMode(BEACON_PIN, OUTPUT);
  digitalWrite(BEACON_PIN, LOW);
  savedBeaconMode = 0;
  beaconReady = false;
}

// Online, these phases replace the cat with a message.
Message message(Phase phase) {
  switch (phase) {
    case Phase::AskIn: return {"Check in?", "Tap to confirm"};
    case Phase::AskOut: return {"Check out?", "Tap to confirm"};
    case Phase::Gps: return {"GPS consent", "Open attendance app"};
    case Phase::Saving: return {"Recording", nullptr};
    case Phase::Changed: return {"State changed", nullptr};
    case Phase::Unverified: return {"Unverified", "Check attendance app"};
    default: return {nullptr, nullptr};
  }
}

bool catShown(bool offline) {
  return animation.visible() && (offline || !message(reading.phase).headline);
}

// Rows above split move down a pixel, squashing the top of the cat.
void drawCat(uint8_t frame, int dx, int dy, uint8_t split) {
  const uint8_t *bitmap = CAT_FRAMES[frame];
  const int x = (128 - CAT_WIDTH) / 2 + dx;
  if (!split) {
    oled.drawBitmap(x, dy, bitmap, CAT_WIDTH, CAT_HEIGHT, SSD1306_WHITE);
    return;
  }
  oled.drawBitmap(x, dy + 1, bitmap, CAT_WIDTH, split, SSD1306_WHITE);
  oled.drawBitmap(x, dy + split, bitmap + split * (CAT_WIDTH / 8), CAT_WIDTH, CAT_HEIGHT - split, SSD1306_WHITE);
}

void drawReaction(const CatStep &scene) {
  for (uint16_t i = scene.mark; i < scene.mark + scene.marks; ++i) {
    const CatMark &mark = CAT_MARKS[i];
    const CatSprite &sprite = CAT_SPRITES[mark.sprite];
    if (sprite.mask != CAT_NO_BITS) {
      oled.drawBitmap(mark.x, mark.y, CAT_SPRITE_BITS + sprite.mask, sprite.width, sprite.height, SSD1306_BLACK);
    }
    oled.drawBitmap(mark.x, mark.y, CAT_SPRITE_BITS + sprite.ink, sprite.width, sprite.height,
                    sprite.invert ? SSD1306_INVERSE : SSD1306_WHITE);
  }
}

void render(bool offline) {
  if (!displayReady) return;
  oled.clearDisplay();
  oled.setTextColor(SSD1306_WHITE);
  const Message shown = message(reading.phase);
  if (!offline && shown.headline) {
    const uint8_t size = strlen(shown.headline) <= 10 ? 2 : 1;
    centered(shown.headline, size, shown.hint ? 17 : 26);
    if (shown.hint) centered(shown.hint, 1, 40);
  } else if (!animation.visible()) {
    centered("NO DATA", 2, 24);
  } else {
    const CatStep *scene = animation.scene();
    if (scene) {
      drawCat(scene->frame == CAT_BASE_FRAME ? animation.frame() : scene->frame, scene->dx, scene->dy, scene->split);
      drawReaction(*scene);
    } else {
      drawCat(animation.frame(), 0, 0, 0);
    }
    if (offline) {
      centered("OFFLINE", 1, 4);
    } else if (reading.quality == Reading::Stale) {
      oled.setTextSize(1);
      oled.setCursor(122, 0);
      oled.print('?');
    }
  }
  // The top edge fills while a hold runs and drains while a prompt waits.
  const uint8_t topBar = holdBar ? holdBar : promptBar;
  if (!offline && topBar) {
    oled.fillRect(0, 0, 128, 3, SSD1306_BLACK);
    oled.fillRect(0, 0, topBar, 2, SSD1306_WHITE);
  }
  oled.display();
}

// The onboard RGB LED shows status: red offline, teal while locked or without Odoo,
// green when checked in, and amber when checked out.
uint32_t ledColor = UINT32_MAX;
uint8_t breath(uint32_t now) {
  constexpr uint32_t half = BREATH_MS / 2;
  const uint32_t phase = now % BREATH_MS;
  const uint32_t rise = phase < half ? phase : BREATH_MS - phase;
  return uint8_t(1 + rise * rise * (LED_MAX - 1) / (half * half)); // eased, never fully dark
}

void showStatus(bool offline, uint32_t now) {
  uint8_t red = 0, green = 0, blue = 0;
  if (offline) {
    red = breath(now);
  } else if (reading.phase == Phase::Locked || reading.quality == Reading::Unavailable) {
    const uint8_t level = reading.phase == Phase::Locked ? LED_MAX : breath(now);
    green = max<uint8_t>(1, level * 2 / 3);
    blue = max<uint8_t>(1, level / 2);
  } else if (reading.attendance == Reading::In) {
    green = LED_MAX * 2 / 3;
  } else {
    red = LED_MAX;
    green = LED_MAX / 3;
  }
  const uint32_t color = uint32_t(red) << 16 | uint32_t(green) << 8 | blue;
  if (color == ledColor) return;
  ledColor = color;
  rgbLedWrite(RGB_PIN, red, green, blue);
}

bool present(uint8_t address) {
  Wire.beginTransmission(address);
  return Wire.endTransmission() == 0;
}

void setup() {
  pinMode(BEACON_PIN, OUTPUT);
  digitalWrite(BEACON_PIN, LOW);
  rgbLedWrite(RGB_PIN, 0, 0, 0);
  pinMode(BUTTON_PIN, INPUT_PULLUP);
  startBeacon();
  Serial.begin(115200);
  // Do not wait for Serial: the screen must boot without an open PC connection.
  Wire.begin(SDA_PIN, SCL_PIN);
  Wire.setTimeOut(50);
  uint8_t address = ADDRESS_OVERRIDE;
  if (!address) address = present(0x3C) ? 0x3C : (present(0x3D) ? 0x3D : 0);
  displayReady = address && present(address) && oled.begin(SSD1306_SWITCHCAPVCC, address, false, false);
  if (displayReady) {
    oled.setRotation(ROTATION);
    oled.setTextWrap(false);
    render(true);
  } else {
    Serial.println("Odoo display: OLED not found; check wiring and address");
  }
}

void loop() {
  const uint32_t now = millis();
  bool resetButton = false;
  bool changed = false;
  // Bounded input work so a noisy connection cannot prevent timeout/rendering.
  for (unsigned i = 0; i < 256 && Serial.available(); ++i) {
    Reading next;
    if (parser.push(char(Serial.read()), next)) {
      if (strcmp(reading.session, next.session)
          || (reading.phase == Phase::Locked) != (next.phase == Phase::Locked)) {
        resetButton = true;
        cancelledPrompt = 0;
      }
      // Until wterm reads the cancel, its frames still offer the cancelled prompt.
      if (next.prompt && next.prompt == cancelledPrompt) {
        next.phase = Phase::Ready;
        next.prompt = 0;
      }
      // Every frame gets an answer, so the host learns the version even if one is lost.
      Serial.printf("WTERM_FW\t3\t%s\t%lu\n", next.session, (unsigned long)FIRMWARE_VERSION);
      reading = next;
      lastFrame = now;
      changed = true;
    }
  }
  const bool offline = !reading.session[0] || uint32_t(now - lastFrame) >= OFFLINE_MS;
  if (resetButton || offline != wasOffline) button.reset(now);
  uint8_t bar = 0;
  uint8_t waiting = 0;
  // The countdown starts when the prompt is first seen online, so a reconnect restarts it.
  const bool expired = promptTimeout.update(offline || !displayReady ? 0 : reading.prompt, now);
  if (displayReady) {
    // Offline or while Windows is locked, the button still taps the cat but cannot check in or out.
    const bool attendance = !offline && reading.phase != Phase::Locked;
    const bool canArm = attendance && reading.canArm();
    const auto press = button.update(digitalRead(BUTTON_PIN) == LOW, canArm, attendance ? reading.prompt : 0, now);
    if (press == Button::Arm) {
      Serial.printf("WTERM_BTN\t3\t%s\tarm\n", reading.session);
    } else if (press == Button::Confirm) {
      Serial.printf("WTERM_BTN\t3\t%s\tconfirm\t%lu\n", reading.session, (unsigned long)reading.prompt);
      promptTimeout.settle();
      changed = true;
    } else if (expired) {
      Serial.printf("WTERM_BTN\t3\t%s\tcancel\t%lu\n", reading.session, (unsigned long)reading.prompt);
      cancelledPrompt = reading.prompt;
      reading.phase = Phase::Ready;
      reading.prompt = 0;
      changed = true;
    }
    if (press == Button::Tap && catShown(offline)) changed = animation.tap(now, esp_random()) || changed;
    if (attendance) {
      const uint32_t held = button.holding(canArm, now);
      bar = uint8_t(held * (128 / HOLD_BAR_STEP) / Button::HoldMs * HOLD_BAR_STEP);
      waiting = uint8_t((promptTimeout.left(now) * (128 / HOLD_BAR_STEP) + PromptTimeout::TimeoutMs - 1)
                        / PromptTimeout::TimeoutMs * HOLD_BAR_STEP);
    }
  }
  if (waiting != promptBar) {
    promptBar = waiting;
    changed = true;
  }
  if (bar != holdBar) {
    holdBar = bar;
    changed = true;
  }
  if (!catShown(offline)) animation.stopReaction();
  changed = animation.update(now, reading, offline) || changed;
  if (changed || offline != wasOffline) render(offline);
  wasOffline = offline;
  showWarning(reading.warning(offline), millis());
  showStatus(offline, millis());
  delay(5);
}
