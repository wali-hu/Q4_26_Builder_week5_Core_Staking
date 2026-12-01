use anchor_lang::prelude::*;
use anchor_spl::token_interface::{mint_to_checked, MintToChecked};
use mpl_core::{
    accounts::{BaseAssetV1, BaseCollectionV1},
    fetch_plugin, list_plugins,
    instructions::{AddPluginV1CpiBuilder, UpdateCollectionPluginV1CpiBuilder, UpdatePluginV1CpiBuilder},
    types::{Attribute, Attributes, FreezeDelegate, Key, Plugin, PluginAuthority, PluginType, UpdateAuthority},
    DataBlob,
};

use crate::{constants::*, errors::StakingError};

/// Loads a Core asset and checks: owned by Core, key AssetV1, owner == `user`,
/// update authority == `Collection(collection)`.
pub fn load_asset(asset: &AccountInfo, user: &Pubkey, collection: &Pubkey) -> Result<BaseAssetV1> {
    require_keys_eq!(*asset.owner, mpl_core::ID, StakingError::InvalidAsset);
    // A burned asset is a 1-byte account with Key::Uninitialized (0).
    require!(asset.try_borrow_data()?.first() == Some(&(Key::AssetV1 as u8)), StakingError::InvalidAsset);
    let base = BaseAssetV1::try_from(asset).map_err(|_| error!(StakingError::InvalidAsset))?;
    require_keys_eq!(base.owner, *user, StakingError::InvalidOwner);
    require!(
        base.update_authority == UpdateAuthority::Collection(*collection),
        StakingError::InvalidCollection
    );
    Ok(base)
}

/// The collection must be a Core collection whose update authority is our PDA.
pub fn check_collection(collection: &AccountInfo, update_authority: &Pubkey) -> Result<()> {
    require_keys_eq!(*collection.owner, mpl_core::ID, StakingError::InvalidCollection);
    // BaseCollectionV1::try_from does not check the Key byte, so an AssetV1 would parse too.
    require!(
        collection.try_borrow_data()?.first() == Some(&(Key::CollectionV1 as u8)),
        StakingError::InvalidCollection
    );
    let base = BaseCollectionV1::try_from(collection).map_err(|_| error!(StakingError::InvalidCollection))?;
    require_keys_eq!(base.update_authority, *update_authority, StakingError::InvalidCollection);
    Ok(())
}

/// Staking state stored in the asset's Attributes plugin.
pub struct StakeInfo {
    /// Whether the Attributes plugin exists yet (first stake adds it).
    pub exists: bool,
    pub staked: bool,
    pub staked_at: i64,
    pub last_claimed: i64,
    /// Full attribute list, so unrelated keys are kept on update.
    pub list: Vec<Attribute>,
}

fn get<'a>(list: &'a [Attribute], key: &str) -> Option<&'a str> {
    list.iter().find(|a| a.key == key).map(|a| a.value.as_str())
}

pub fn set(list: &mut Vec<Attribute>, key: &str, value: String) {
    match list.iter_mut().find(|a| a.key == key) {
        Some(a) => a.value = value,
        None => list.push(Attribute { key: key.to_string(), value }),
    }
}

fn parse_i64(v: Option<&str>) -> Result<i64> {
    v.ok_or(StakingError::InvalidAttribute)?
        .parse::<i64>()
        .map_err(|_| error!(StakingError::InvalidAttribute))
}

/// `base` is the asset already loaded by `load_asset`. "No Attributes plugin yet" is decided
/// from the plugin registry; if the plugin is listed, a read failure is an error, not "absent".
pub fn read_stake_info(asset: &AccountInfo, base: &BaseAssetV1) -> Result<StakeInfo> {
    let has_attributes = base.len() < asset.data_len()
        && list_plugins(&asset.try_borrow_data()?)
            .map_err(|_| error!(StakingError::InvalidAsset))?
            .contains(&PluginType::Attributes);
    if !has_attributes {
        return Ok(StakeInfo { exists: false, staked: false, staked_at: 0, last_claimed: 0, list: vec![] });
    }
    match fetch_plugin::<BaseAssetV1, Attributes>(asset, PluginType::Attributes) {
        Err(_) => err!(StakingError::InvalidAttribute),
        Ok((_, attrs, _)) => {
            let list = attrs.attribute_list;
            let staked = get(&list, KEY_STAKED) == Some("true");
            let (staked_at, last_claimed) = if staked {
                (parse_i64(get(&list, KEY_STAKED_AT))?, parse_i64(get(&list, KEY_LAST_CLAIMED))?)
            } else {
                (0, 0)
            };
            Ok(StakeInfo { exists: true, staked, staked_at, last_claimed, list })
        }
    }
}

/// Full days between `from` and `now`.
pub fn full_days(now: i64, from: i64) -> Result<u64> {
    let elapsed = now.checked_sub(from).ok_or(StakingError::Overflow)?;
    require!(elapsed >= 0, StakingError::InvalidAttribute);
    Ok((elapsed / SECONDS_PER_DAY) as u64)
}

/// Applies +1 / -1 to the decimal string stored in the collection's `total_staked` attribute.
pub fn apply_delta(current: &str, delta: i64) -> Result<String> {
    let n: u64 = current.parse().map_err(|_| error!(StakingError::InvalidAttribute))?;
    let r = if delta >= 0 {
        n.checked_add(delta as u64).ok_or(StakingError::Overflow)?
    } else {
        n.checked_sub(delta.unsigned_abs()).ok_or(StakingError::Underflow)?
    };
    Ok(r.to_string())
}

/// The Core accounts every staking CPI needs, plus the PDA signer seeds.
pub struct CoreCtx<'a, 'b> {
    pub core: &'b AccountInfo<'a>,
    pub asset: &'b AccountInfo<'a>,
    pub collection: &'b AccountInfo<'a>,
    pub payer: &'b AccountInfo<'a>,
    pub update_authority: &'b AccountInfo<'a>,
    pub system_program: &'b AccountInfo<'a>,
}

impl<'a, 'b> CoreCtx<'a, 'b> {
    /// Writes the asset's Attributes (add on first stake, update afterwards). Signed by the PDA.
    pub fn write_attributes(&self, exists: bool, list: Vec<Attribute>, seeds: &[&[u8]]) -> Result<()> {
        let plugin = Plugin::Attributes(Attributes { attribute_list: list });
        if exists {
            UpdatePluginV1CpiBuilder::new(self.core)
                .asset(self.asset)
                .collection(Some(self.collection))
                .payer(self.payer)
                .authority(Some(self.update_authority))
                .system_program(self.system_program)
                .plugin(plugin)
                .invoke_signed(&[seeds])?;
        } else {
            AddPluginV1CpiBuilder::new(self.core)
                .asset(self.asset)
                .collection(Some(self.collection))
                .payer(self.payer)
                .authority(Some(self.update_authority))
                .system_program(self.system_program)
                .plugin(plugin)
                .init_authority(PluginAuthority::UpdateAuthority)
                .invoke_signed(&[seeds])?;
        }
        Ok(())
    }

    /// Freeze or thaw through the FreezeDelegate, whose authority is the PDA.
    pub fn set_frozen(&self, frozen: bool, seeds: &[&[u8]]) -> Result<()> {
        UpdatePluginV1CpiBuilder::new(self.core)
            .asset(self.asset)
            .collection(Some(self.collection))
            .payer(self.payer)
            .authority(Some(self.update_authority))
            .system_program(self.system_program)
            .plugin(Plugin::FreezeDelegate(FreezeDelegate { frozen }))
            .invoke_signed(&[seeds])?;
        Ok(())
    }

    /// total_staked += delta on the collection's Attributes. Only the PDA can do this.
    pub fn bump_total_staked(&self, delta: i64, seeds: &[&[u8]]) -> Result<()> {
        let (_, attrs, _) = fetch_plugin::<BaseCollectionV1, Attributes>(self.collection, PluginType::Attributes)
            .map_err(|_| error!(StakingError::InvalidAttribute))?;
        let mut list = attrs.attribute_list;
        let current = get(&list, KEY_TOTAL_STAKED).ok_or(StakingError::InvalidAttribute)?.to_string();
        set(&mut list, KEY_TOTAL_STAKED, apply_delta(&current, delta)?);
        UpdateCollectionPluginV1CpiBuilder::new(self.core)
            .collection(self.collection)
            .payer(self.payer)
            .authority(Some(self.update_authority))
            .system_program(self.system_program)
            .plugin(Plugin::Attributes(Attributes { attribute_list: list }))
            .invoke_signed(&[seeds])?;
        Ok(())
    }
}

/// Mint reward tokens, signed by the config PDA (the mint authority).
pub fn mint_rewards<'a>(
    token_program: &AccountInfo<'a>,
    mint: &AccountInfo<'a>,
    to: &AccountInfo<'a>,
    config: &AccountInfo<'a>,
    config_seeds: &[&[u8]],
    amount: u64,
) -> Result<()> {
    if amount == 0 {
        return Ok(());
    }
    mint_to_checked(
        CpiContext::new_with_signer(
            *token_program.key,
            MintToChecked { mint: mint.clone(), to: to.clone(), authority: config.clone() },
            &[config_seeds],
        ),
        amount,
        REWARD_DECIMALS,
    )
}
