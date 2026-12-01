pub const UPDATE_AUTHORITY_SEED: &[u8] = b"update_authority";
pub const CONFIG_SEED: &[u8] = b"config";
pub const REWARDS_SEED: &[u8] = b"rewards";

pub const SECONDS_PER_DAY: i64 = 86_400;
pub const REWARD_DECIMALS: u8 = 6;

// Attribute keys on the asset (staking state) and on the collection (counter).
pub const KEY_STAKED: &str = "staked";
pub const KEY_STAKED_AT: &str = "staked_at";
pub const KEY_LAST_CLAIMED: &str = "last_claimed";
pub const KEY_TOTAL_STAKED: &str = "total_staked";

// Task 2 (Oracle time-based transfer)
pub const ORACLE_SEED: &[u8] = b"oracle";
pub const CRANK_VAULT_SEED: &[u8] = b"crank_vault";
pub const OPEN_SECOND: i64 = 9 * 3_600; // 09:00 UTC
pub const CLOSE_SECOND: i64 = 17 * 3_600; // 17:00 UTC
pub const CRANK_WINDOW_SECONDS: i64 = 300; // reward only in the first 5 minutes after a boundary
/// Core `ExternalCheckResult` flags: bit 0 listen, bit 1 approve, bit 2 reject.
pub const CAN_REJECT: u32 = 0x4;
/// Borsh tag of `OracleValidation::V1` (0 is Uninitialized).
pub const ORACLE_VALIDATION_V1: u8 = 1;
