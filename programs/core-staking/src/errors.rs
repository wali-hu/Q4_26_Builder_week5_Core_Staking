use anchor_lang::prelude::*;

#[error_code]
pub enum StakingError {
    #[msg("Account is not a Metaplex Core asset")]
    InvalidAsset, // 6000
    #[msg("Signer is not the owner of the asset")]
    InvalidOwner, // 6001
    #[msg("Asset or collection does not belong to this staking collection")]
    InvalidCollection, // 6002
    #[msg("Asset is already staked")]
    AlreadyStaked, // 6003
    #[msg("Asset is not staked")]
    NotStaked, // 6004
    #[msg("Freeze period has not elapsed")]
    FreezePeriodNotElapsed, // 6005
    #[msg("No full day of rewards to claim yet")]
    NothingToClaim, // 6006
    #[msg("Stored attribute is missing or malformed")]
    InvalidAttribute, // 6007
    #[msg("Arithmetic overflow")]
    Overflow, // 6008
    #[msg("Counter would go below zero")]
    Underflow, // 6009
    #[msg("The burn delegate authority is no longer held by this program")]
    BurnDelegateNotHeld, // 6010
    #[msg("Vault funding must be 0 or at least the rent-exempt minimum")]
    VaultFundingBelowRent, // 6011
}
