pub const LED_COUNT: usize = 6;

pub const READY_PAUSE_MS: u64 = 1_000;
pub const BOOT_ANIMATION_MS: u64 = 100;
pub const BOOT_ANIMATION_STEPS: u32 = 10;

pub const PATROL_DUTY: u16 = 470;
pub const TURN_DUTY: u16 = 540;
pub const BACKOFF_DUTY: u16 = 500;
pub const SELF_TEST_SINGLE_DUTY: u16 = 650;
pub const SELF_TEST_DRIVE_DUTY: u16 = 560;
pub const SELF_TEST_SINGLE_MS: u64 = 420;
pub const SELF_TEST_DRIVE_MS: u64 = 520;
pub const SELF_TEST_PAUSE_MS: u64 = 260;
pub const PATROL_PULSE_MS: u64 = 150;
pub const PATROL_PAUSE_MS: u64 = 90;
pub const PATROL_GUARD_STEP_MS: u64 = 45;
pub const PATROL_MEASURE_SETTLE_MS: u64 = 18;
pub const TURN_SETTLE_MS: u64 = 180;
pub const TURN_GUARD_STEP_MS: u64 = 120;
pub const BACKOFF_STEP_MS: u64 = 130;
pub const BACKOFF_MAX_MS: u64 = 780;
pub const CRITICAL_BACKOFF_MAX_MS: u64 = 1_100;

pub const STOP_THRESHOLD_CM: u16 = 24;
pub const CLEAR_THRESHOLD_CM: u16 = 38;
pub const CRITICAL_THRESHOLD_CM: u16 = 14;
pub const BACKOFF_TARGET_CM: u16 = 32;

pub const FRONT_RETRY_COUNT: u8 = 2;
pub const RADAR_RETRY_COUNT: u8 = 1;
pub const ULTRASONIC_WAIT_START_MS: u64 = 12;
pub const ULTRASONIC_PULSE_TIMEOUT_MS: u64 = 24;

pub const SCAN_SETTLE_MS: u64 = 145;
pub const SCAN_RETRY_COUNT: u8 = 2;
pub const SAFE_RETRY_DELAY_MS: u64 = 1_600;
pub const SAFE_CRITICAL_HITS: u8 = 2;
pub const SAFE_INVALID_SCAN_LIMIT: u8 = 2;
pub const TURN_SIMILARITY_BAND_CM: u16 = 10;
pub const TURN_MS_30: u64 = 300;
pub const TURN_MS_60: u64 = 520;
pub const TURN_MS_90: u64 = 760;

pub const SERVO_PERIOD_US: u16 = 20_000;
pub const SERVO_MIN_US: u16 = 1_050;
pub const SERVO_CENTER_US: u16 = 1_500;
pub const SERVO_MAX_US: u16 = 1_950;
pub const SERVO_STEP_US: u16 = 28;
pub const SERVO_STEP_DELAY_MS: u64 = 12;

pub const SCAN_ANGLES_DEG: [i16; 5] = [0, -85, 85, -45, 45];

pub const OLED_I2C_ADDRESS: u8 = 0x3C;

pub const MD1_A_INVERTED: bool = true;
pub const MD1_B_INVERTED: bool = true;
pub const MD2_A_INVERTED: bool = false;
pub const MD2_B_INVERTED: bool = false;
