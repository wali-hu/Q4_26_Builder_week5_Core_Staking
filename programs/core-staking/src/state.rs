use anchor_lang::prelude::*;

/// One per collection, PDA ["config", collection].
#[account]
#[derive(InitSpace)]
pub struct Config {
    /// The only wallet allowed to mint assets into the collection.
    pub admin: Pubkey,
    /// Reward base units (6 decimals) per full staked day.
    pub points_per_day: u64,
    /// One-time bonus in base units for burning a staked asset.
    pub burn_bonus: u64,
    /// Minimum days staked before unstake is allowed.
    pub freeze_period_days: u16,
    pub config_bump: u8,
    pub rewards_bump: u8,
    pub update_authority_bump: u8,
}

/// Same Borsh encoding as mpl-core `ExternalValidationResult` (Approved 0, Rejected 1, Pass 2).
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, PartialEq, Eq, InitSpace, Debug)]
pub enum ExternalResult {
    Approved,
    Rejected,
    Pass,
}

/// Same Borsh encoding as mpl-core `OracleValidation::V1 { create, transfer, burn, update }`:
/// a 1-byte enum tag (1 = V1) and four results.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, PartialEq, Eq, InitSpace, Debug)]
pub struct OracleValidationV1 {
    pub tag: u8,
    pub create: ExternalResult,
    pub transfer: ExternalResult,
    pub burn: ExternalResult,
    pub update: ExternalResult,
}

/// PDA ["oracle", collection]. Core reads `validation` at offset 8 (ValidationResultsOffset::Anchor),
/// so it MUST stay the first field.
#[account]
#[derive(InitSpace)]
pub struct TransferOracle {
    pub validation: OracleValidationV1,
    pub crank_reward: u64,
    pub oracle_bump: u8,
    pub vault_bump: u8,
}
