#pragma once
#include <stdint.h>

// The board reports this number to either host. wOdoo reads it when it is built
// and recommends flashing if a board reports a smaller version. Raise it when
// a firmware change needs boards reflashed.
static constexpr uint32_t FIRMWARE_VERSION = 1;
