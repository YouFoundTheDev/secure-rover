pub const LED_COUNT: usize = 6;

pub const BOOT_ANIMATION_MS: u64 = 100;
pub const BOOT_ANIMATION_STEPS: u32 = 10;
pub const READY_PAUSE_MS: u64 = 850;

pub const PATROL_DUTY: i16 = 650;
pub const PATROL_COMMIT_DUTY: i16 = 610;
pub const TURN_DUTY: i16 = 860;
pub const TURN_INNER_DUTY: i16 = 520;
pub const BACKOFF_DUTY: i16 = 610;
pub const SELF_TEST_SINGLE_DUTY: i16 = 720;
pub const SELF_TEST_DRIVE_DUTY: i16 = 650;

pub const SELF_TEST_SINGLE_MS: u64 = 420;
pub const SELF_TEST_DRIVE_MS: u64 = 520;
pub const SELF_TEST_PAUSE_MS: u64 = 220;
pub const PATROL_PULSE_MS: u64 = 260;
pub const PATROL_PAUSE_MS: u64 = 35;
pub const PATROL_GUARD_STEP_MS: u64 = 65;
pub const PATROL_MEASURE_SETTLE_MS: u64 = 18;
pub const TURN_SETTLE_MS: u64 = 150;
pub const TURN_GUARD_STEP_MS: u64 = 120;
pub const TURN_SENSOR_GRACE_MS: u64 = 320;
pub const BACKOFF_STEP_MS: u64 = 150;
pub const BACKOFF_MAX_MS: u64 = 850;
pub const CRITICAL_BACKOFF_MAX_MS: u64 = 1_200;

pub const STOP_THRESHOLD_CM: u16 = 18;
pub const CLEAR_THRESHOLD_CM: u16 = 30;
pub const CRITICAL_THRESHOLD_CM: u16 = 14;
pub const CAUTION_THRESHOLD_CM: u16 = 24;
pub const SIDE_CLEAR_THRESHOLD_CM: u16 = 22;
pub const SIDE_WARN_THRESHOLD_CM: u16 = 30;
pub const BACKOFF_TARGET_CM: u16 = 26;

pub const FRONT_RETRY_COUNT: u8 = 2;
pub const RADAR_RETRY_COUNT: u8 = 2;
pub const ULTRASONIC_WAIT_START_MS: u64 = 12;
pub const ULTRASONIC_PULSE_TIMEOUT_MS: u64 = 24;

pub const SCAN_SETTLE_MS: u64 = 180;
pub const SCAN_RETRY_COUNT: u8 = 1;
pub const SAFE_RETRY_DELAY_MS: u64 = 1_800;
pub const SAFE_CRITICAL_HITS: u8 = 2;
pub const SAFE_INVALID_SCAN_LIMIT: u8 = 2;
pub const AVOIDANCE_FAIL_SAFE_LIMIT: u8 = 4;
pub const ESCAPE_TURN_ANGLE_DEG: i16 = -70;
pub const UNSTICK_REVERSE_MS: u64 = 420;
pub const UNSTICK_TURN_ANGLE_DEG: i16 = -85;
pub const SHOULDER_CHECK_PERIOD: u8 = 3;
pub const SHOULDER_CHECK_ANGLE_DEG: i16 = 60;
pub const TURN_SIMILARITY_BAND_CM: u16 = 18;
pub const SIDE_EXIT_BONUS_REQUIRED_CM: u16 = 24;
pub const TURN_MS_30: u64 = 360;
pub const TURN_MS_60: u64 = 680;
pub const TURN_MS_90: u64 = 980;
pub const TURN_COMMIT_MS: u32 = 1_000;
pub const BLOCKED_DIRECTION_COOLDOWN_MS: u32 = 3_200;

pub const AUDIO_READY_COOLDOWN_MS: u32 = 2_500;
pub const AUDIO_WARNING_COOLDOWN_MS: u32 = 1_800;
pub const AUDIO_SAFE_COOLDOWN_MS: u32 = 3_200;
pub const WIFI_TELEMETRY_PERIOD_MS: u32 = 150;

pub const SERVO_PERIOD_US: u16 = 20_000;
pub const SERVO_MIN_US: u16 = 1_050;
pub const SERVO_CENTER_US: u16 = 1_500;
pub const SERVO_MAX_US: u16 = 1_950;
pub const SERVO_STEP_US: u16 = 28;
pub const SERVO_STEP_DELAY_MS: u64 = 12;

pub const SCAN_ANGLES_DEG: [i16; 7] = [0, -30, 30, -60, 60, -85, 85];

// Keep these as calibration switches. If the rover physically turns right when
// the OLED says a negative/left angle was chosen, flip TURN_DIRECTION_SIGN.
pub const SERVO_DIRECTION_SIGN: i16 = 1;
pub const TURN_DIRECTION_SIGN: i16 = 1;

pub const OLED_I2C_ADDRESS: u8 = 0x3C;

pub const MD1_A_INVERTED: bool = true;
pub const MD1_B_INVERTED: bool = true;
pub const MD2_A_INVERTED: bool = false;
pub const MD2_B_INVERTED: bool = false;
