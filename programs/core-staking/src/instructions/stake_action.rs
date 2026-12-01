use anchor_lang::prelude::*;
use anchor_spl::{
    associated_token::AssociatedToken,
    token_interface::{Mint, TokenAccount, TokenInterface},
};

use mpl_core::{
    accounts::BaseAssetV1,
    fetch_plugin,
    instructions::{BurnV1CpiBuilder, RemovePluginV1CpiBuilder},
    types::{BurnDelegate, PluginAuthority, PluginType},
};

use crate::{constants::*, errors::StakingError, helpers::*, state::Config};

/// Shared accounts for claim_rewards, unstake and burn_staked_nft (all pay rewards).
#[derive(Accounts)]
pub struct StakeAction<'info> {
    #[account(mut)]
    pub user: Signer<'info>,
    /// CHECK: validated in the handler
    #[account(mut)]
    pub asset: UncheckedAccount<'info>,
    /// CHECK: validated in the handler
    #[account(mut)]
    pub collection: UncheckedAccount<'info>,
    /// CHECK: PDA, the collection's update authority.
    #[account(seeds = [UPDATE_AUTHORITY_SEED, collection.key().as_ref()], bump = config.update_authority_bump)]
    pub update_authority: UncheckedAccount<'info>,
    #[account(seeds = [CONFIG_SEED, collection.key().as_ref()], bump = config.config_bump)]
    pub config: Account<'info, Config>,
    #[account(
        mut,
        seeds = [REWARDS_SEED, config.key().as_ref()],
        bump = config.rewards_bump,
        mint::token_program = token_program
    )]
    pub rewards_mint: InterfaceAccount<'info, Mint>,
    #[account(
        init_if_needed,
        payer = user,
        associated_token::mint = rewards_mint,
        associated_token::authority = user,
        associated_token::token_program = token_program
    )]
    pub user_rewards_ata: InterfaceAccount<'info, TokenAccount>,
    /// CHECK: address constraint
    #[account(address = mpl_core::ID)]
    pub mpl_core_program: UncheckedAccount<'info>,
    pub token_program: Interface<'info, TokenInterface>,
    pub associated_token_program: Program<'info, AssociatedToken>,
    pub system_program: Program<'info, System>,
}

impl<'info> StakeAction<'info> {
    /// Validates the asset and collection and returns the current staking state.
    fn load_staked(&self) -> Result<StakeInfo> {
        let collection_key = self.collection.key();
        let base = load_asset(&self.asset, &self.user.key(), &collection_key)?;
        check_collection(&self.collection, &self.update_authority.key())?;
        let info = read_stake_info(&self.asset, &base)?;
        require!(info.staked, StakingError::NotStaked);
        Ok(info)
    }

    /// Full days since `last_claimed`, their reward, and the new `last_claimed`
    /// (advanced by whole days only, so the leftover part of a day is kept).
    fn pending(&self, info: &StakeInfo, now: i64) -> Result<(u64, u64, i64)> {
        let days = full_days(now, info.last_claimed)?;
        let amount = days.checked_mul(self.config.points_per_day).ok_or(StakingError::Overflow)?;
        let advanced = (days as i64)
            .checked_mul(SECONDS_PER_DAY)
            .and_then(|s| info.last_claimed.checked_add(s))
            .ok_or(StakingError::Overflow)?;
        Ok((days, amount, advanced))
    }

    fn pay(&self, amount: u64) -> Result<()> {
        let collection_key = self.collection.key();
        let config_seeds: &[&[u8]] = &[CONFIG_SEED, collection_key.as_ref(), &[self.config.config_bump]];
        mint_rewards(
            &self.token_program.to_account_info(),
            &self.rewards_mint.to_account_info(),
            &self.user_rewards_ata.to_account_info(),
            &self.config.to_account_info(),
            config_seeds,
            amount,
        )
    }

    pub fn claim_rewards(&mut self) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;
        let info = self.load_staked()?;
        let (days, amount, new_last) = self.pending(&info, now)?;
        require!(days >= 1, StakingError::NothingToClaim);

        let collection_key = self.collection.key();
        let ua_seeds: &[&[u8]] = &[UPDATE_AUTHORITY_SEED, collection_key.as_ref(), &[self.config.update_authority_bump]];
        let (core, asset, collection, user, ua, system) = self.infos();
        let cx = CoreCtx { core: &core, asset: &asset, collection: &collection, payer: &user, update_authority: &ua, system_program: &system };

        // Only the reward clock moves; FreezeDelegate stays frozen, counter unchanged.
        let mut list = info.list;
        set(&mut list, KEY_LAST_CLAIMED, new_last.to_string());
        cx.write_attributes(true, list, ua_seeds)?;
        self.pay(amount)
    }

    pub fn unstake(&mut self) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;
        let info = self.load_staked()?;
        let min = (self.config.freeze_period_days as i64)
            .checked_mul(SECONDS_PER_DAY)
            .ok_or(StakingError::Overflow)?;
        let staked_for = now.checked_sub(info.staked_at).ok_or(StakingError::Overflow)?;
        require!(staked_for >= min, StakingError::FreezePeriodNotElapsed);
        let (_, amount, _) = self.pending(&info, now)?;

        let collection_key = self.collection.key();
        let ua_seeds: &[&[u8]] = &[UPDATE_AUTHORITY_SEED, collection_key.as_ref(), &[self.config.update_authority_bump]];
        let (core, asset, collection, user, ua, system) = self.infos();
        let cx = CoreCtx { core: &core, asset: &asset, collection: &collection, payer: &user, update_authority: &ua, system_program: &system };

        let mut list = info.list;
        set(&mut list, KEY_STAKED, "false".to_string());
        set(&mut list, KEY_STAKED_AT, "0".to_string());
        set(&mut list, KEY_LAST_CLAIMED, "0".to_string());
        cx.write_attributes(true, list, ua_seeds)?;

        // Thaw (PDA is the FreezeDelegate authority), then the OWNER removes both
        // owner-managed delegates. Core refuses to remove a frozen FreezeDelegate, so thaw first.
        cx.set_frozen(false, ua_seeds)?;
        for plugin_type in [PluginType::FreezeDelegate, PluginType::BurnDelegate] {
            RemovePluginV1CpiBuilder::new(&core)
                .asset(&asset)
                .collection(Some(&collection))
                .payer(&user)
                .authority(Some(&user))
                .system_program(&system)
                .plugin_type(plugin_type)
                .invoke()?;
        }

        cx.bump_total_staked(-1, ua_seeds)?;
        self.pay(amount)
    }

    pub fn burn_staked_nft(&mut self) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;
        let info = self.load_staked()?;
        let (_, pending, _) = self.pending(&info, now)?;
        let amount = pending.checked_add(self.config.burn_bonus).ok_or(StakingError::Overflow)?;

        // The owner can revoke the BurnDelegate while staked (Core allows it). Fail early with
        // a clear error instead of Core's NoApprovals deep inside the burn CPI.
        let (burn_authority, _, _) = fetch_plugin::<BaseAssetV1, BurnDelegate>(&self.asset, PluginType::BurnDelegate)
            .map_err(|_| error!(StakingError::BurnDelegateNotHeld))?;
        require!(burn_authority == PluginAuthority::UpdateAuthority, StakingError::BurnDelegateNotHeld);

        let collection_key = self.collection.key();
        let ua_seeds: &[&[u8]] = &[UPDATE_AUTHORITY_SEED, collection_key.as_ref(), &[self.config.update_authority_bump]];
        let (core, asset, collection, user, ua, system) = self.infos();
        let cx = CoreCtx { core: &core, asset: &asset, collection: &collection, payer: &user, update_authority: &ua, system_program: &system };

        // A frozen FreezeDelegate rejects burn, so thaw first; then the PDA burns as the
        // BurnDelegate authority. The user (payer) gets the reclaimed rent.
        cx.set_frozen(false, ua_seeds)?;
        BurnV1CpiBuilder::new(&core)
            .asset(&asset)
            .collection(Some(&collection))
            .payer(&user)
            .authority(Some(&ua))
            .system_program(Some(&system))
            .invoke_signed(&[ua_seeds])?;

        cx.bump_total_staked(-1, ua_seeds)?;
        self.pay(amount)
    }

    fn infos(&self) -> (AccountInfo<'info>, AccountInfo<'info>, AccountInfo<'info>, AccountInfo<'info>, AccountInfo<'info>, AccountInfo<'info>) {
        (
            self.mpl_core_program.to_account_info(),
            self.asset.to_account_info(),
            self.collection.to_account_info(),
            self.user.to_account_info(),
            self.update_authority.to_account_info(),
            self.system_program.to_account_info(),
        )
    }
}
