//! Openswap Taker N-API bindings
//!
//! This module provides N-API bindings for the openswap taker functionality.

use crate::lightning::{
  configure_ldk, LdkServerConfig, LnRoutedSwapParams, LnRoutedSwapReport, LnSwapParams,
  LnSwapReport, LnSwapStatus,
};
use crate::types::{
  Address, AddressType, Amount, BackendConfig, Balances, GetTransactionResultDetail,
  ListTransactionResult, ListUnspentResultEntry, MakerOfferCandidate, Offer, OfferBook, OutPoint,
  RPCConfig as RpcConfig, RestoreOptions, ScriptBuf, SignedAmountSats, SwapReport, Txid,
  UtxoSpendInfo, WalletTxInfo,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;
use openswap::{
  bitcoin::{
    address::NetworkUnchecked, Address as BitcoinAddress, Amount as csAmount,
    OutPoint as BitcoinOutPoint, Txid as csTxid,
  },
  protocol::ProtocolVersion,
  taker::{
    api::{
      ConnectionType, SwapParams as OpenswapSwapParams, Taker as OpenswapTaker, TakerInitConfig,
    },
    error::TakerError as OpenswapTakerError,
    offers::{MakerAddress, OfferSyncClient},
  },
  wallet::{
    ffi, AddressType as csAddressType, BackendConfig as OpenswapBackendConfig,
    CoreRpcConfig as OpenswapCoreRpcConfig, RestoreOptions as csRestoreOptions,
    UTXOSpendInfo as csUtxoSpendInfo, Wallet,
  },
};
use std::{
  path::{Path, PathBuf},
  str::FromStr,
  sync::{atomic::AtomicBool, Arc, Mutex, MutexGuard},
};
use zeroize::Zeroizing;

#[napi(object)]
pub struct SwapParams {
  pub protocol: Option<String>,
  pub send_amount: i64,
  pub maker_count: u32,
  pub tx_count: Option<u32>,
  pub required_confirms: Option<u32>,
  pub manually_selected_outpoints: Option<Vec<OutPoint>>,
  pub preferred_makers: Option<Vec<String>>,
  pub payment_address: Option<String>,
  pub max_input_budget: Option<u32>,
  pub feerate: Option<i64>,
}

fn checked_satoshi_amount(amount: i64) -> Result<u64> {
  u64::try_from(amount).map_err(|_| napi::Error::from_reason("Amount must be non-negative"))
}

fn checked_feerate(feerate: i64) -> Result<u64> {
  u64::try_from(feerate).map_err(|_| napi::Error::from_reason("Feerate must be non-negative"))
}

impl TryFrom<SwapParams> for OpenswapSwapParams {
  type Error = napi::Error;

  fn try_from(params: SwapParams) -> Result<Self> {
    let protocol = match params.protocol.as_deref().unwrap_or("Legacy") {
      "Legacy" | "legacy" => ProtocolVersion::Legacy,
      "Taproot" | "taproot" => ProtocolVersion::Taproot,
      other => {
        return Err(napi::Error::from_reason(format!(
          "Invalid protocol: {} (expected legacy or taproot)",
          other
        )));
      }
    };

    let send_amount = csAmount::from_sat(checked_satoshi_amount(params.send_amount)?);

    let manually_selected_outpoints = params
      .manually_selected_outpoints
      .map(|outpoints| {
        outpoints
          .into_iter()
          .map(|outpoint| {
            let txid = csTxid::from_str(&outpoint.txid)
              .map_err(|error| napi::Error::from_reason(format!("Invalid txid: {error}")))?;
            Ok(BitcoinOutPoint::new(txid, outpoint.vout))
          })
          .collect::<Result<Vec<_>, _>>()
      })
      .transpose()?;

    let payment_address = params
      .payment_address
      .map(|address| {
        BitcoinAddress::<NetworkUnchecked>::from_str(&address).map_err(|error| {
          napi::Error::from_reason(format!("Invalid payment address '{address}': {error}"))
        })
      })
      .transpose()?;

    let mut openswap_params =
      OpenswapSwapParams::new(protocol, send_amount, params.maker_count as usize);
    if let Some(tx_count) = params.tx_count {
      openswap_params.tx_count = tx_count;
    }
    if let Some(max_input_budget) = params.max_input_budget {
      openswap_params.max_input_budget = max_input_budget;
    }
    if let Some(feerate) = params.feerate {
      openswap_params.feerate = checked_feerate(feerate)?;
    }
    if let Some(required_confirms) = params.required_confirms {
      openswap_params.required_confirms = required_confirms;
    }
    openswap_params.manually_selected_outpoints = manually_selected_outpoints;
    openswap_params.preferred_makers = params.preferred_makers;
    openswap_params.payment_address = payment_address;

    Ok(openswap_params)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn params(protocol: Option<&str>, send_amount: i64) -> SwapParams {
    SwapParams {
      protocol: protocol.map(str::to_owned),
      send_amount,
      maker_count: 2,
      tx_count: None,
      required_confirms: None,
      manually_selected_outpoints: None,
      preferred_makers: None,
      payment_address: None,
      max_input_budget: None,
      feerate: None,
    }
  }

  #[test]
  fn satoshi_amount_rejects_negative_values_and_preserves_boundaries() {
    assert_eq!(checked_satoshi_amount(0).unwrap(), 0);
    assert_eq!(checked_satoshi_amount(i64::MAX).unwrap(), i64::MAX as u64);
    assert_eq!(
      checked_satoshi_amount(-1).unwrap_err().reason,
      "Amount must be non-negative"
    );
  }

  #[test]
  fn swap_params_apply_documented_defaults_and_accept_both_protocol_cases() {
    let defaults = OpenswapSwapParams::try_from(params(None, 50_000)).unwrap();
    assert_eq!(defaults.protocol, ProtocolVersion::Legacy);
    assert_eq!(defaults.send_amount.to_sat(), 50_000);
    assert_eq!(defaults.maker_count, 2);
    assert_eq!(defaults.tx_count, 2);
    assert_eq!(defaults.max_input_budget, 2);
    assert_eq!(defaults.feerate, 1);
    assert_eq!(defaults.required_confirms, 1);

    let mut explicit = params(None, 50_000);
    explicit.tx_count = Some(4);
    explicit.max_input_budget = Some(3);
    explicit.feerate = Some(4);
    explicit.required_confirms = Some(6);
    let explicit = OpenswapSwapParams::try_from(explicit).unwrap();
    assert_eq!(explicit.tx_count, 4);
    assert_eq!(explicit.max_input_budget, 3);
    assert_eq!(explicit.feerate, 4);
    assert_eq!(explicit.required_confirms, 6);

    for value in ["Legacy", "legacy"] {
      assert_eq!(
        OpenswapSwapParams::try_from(params(Some(value), 1))
          .unwrap()
          .protocol,
        ProtocolVersion::Legacy
      );
    }
    for value in ["Taproot", "taproot"] {
      assert_eq!(
        OpenswapSwapParams::try_from(params(Some(value), 1))
          .unwrap()
          .protocol,
        ProtocolVersion::Taproot
      );
    }
  }

  #[test]
  fn swap_params_validate_user_supplied_protocol_outpoint_address_and_feerate() {
    let protocol_error = OpenswapSwapParams::try_from(params(Some("Unified"), 1)).unwrap_err();
    assert_eq!(
      protocol_error.reason,
      "Invalid protocol: Unified (expected legacy or taproot)"
    );

    let invalid_txid = "not-a-txid";
    let txid_error = csTxid::from_str(invalid_txid).unwrap_err();
    let mut invalid_outpoint = params(None, 1);
    invalid_outpoint.manually_selected_outpoints = Some(vec![OutPoint {
      txid: invalid_txid.to_owned(),
      vout: 0,
    }]);
    assert_eq!(
      OpenswapSwapParams::try_from(invalid_outpoint)
        .unwrap_err()
        .reason,
      format!("Invalid txid: {txid_error}")
    );

    let invalid_address = "not-an-address";
    let address_error = BitcoinAddress::<NetworkUnchecked>::from_str(invalid_address).unwrap_err();
    let mut invalid_address_params = params(None, 1);
    invalid_address_params.payment_address = Some(invalid_address.to_owned());
    assert_eq!(
      OpenswapSwapParams::try_from(invalid_address_params)
        .unwrap_err()
        .reason,
      format!("Invalid payment address '{invalid_address}': {address_error}")
    );

    let mut negative_feerate = params(None, 1);
    negative_feerate.feerate = Some(-1);
    assert_eq!(
      OpenswapSwapParams::try_from(negative_feerate)
        .unwrap_err()
        .reason,
      "Feerate must be non-negative"
    );
  }
}

#[napi]
pub struct Taker {
  inner: Arc<Mutex<OpenswapTaker>>,
  /// Clone-able client for the background offer sync service. Used by the
  /// async sync method so it can run without holding `inner`'s Mutex, leaving
  /// other Taker calls free to proceed concurrently.
  offer_sync: OfferSyncClient,
}

impl Taker {
  fn lock_taker(&self) -> Result<MutexGuard<'_, OpenswapTaker>> {
    self
      .inner
      .lock()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire taker lock: {e}")))
  }
}

fn lightning_error(error: OpenswapTakerError) -> napi::Error {
  let message = match error {
    OpenswapTakerError::General(message) => message,
    other => format!("{other:?}"),
  };
  napi::Error::from_reason(message)
}

/// AsyncTask that runs `sync_offerbook_and_wait` on libuv's worker pool so the
/// JS event loop is not blocked. Resolves to `undefined` on success. Uses the
/// `OfferSyncClient` directly (no `inner` Mutex), so other taker methods can
/// run in parallel during the sync.
pub struct SyncOfferbookTask {
  client: OfferSyncClient,
}

impl Task for SyncOfferbookTask {
  type Output = ();
  type JsValue = ();

  fn compute(&mut self) -> Result<Self::Output> {
    self
      .client
      .sync_and_wait()
      .map_err(|e| napi::Error::from_reason(format!("Offerbook sync error: {:?}", e)))
  }

  fn resolve(&mut self, _env: Env, _output: Self::Output) -> Result<Self::JsValue> {
    Ok(())
  }
}

/// AsyncTask that runs a single-maker poll on libuv's worker pool. Uses the
/// `OfferSyncClient` directly (no `inner` Mutex), so other taker methods can
/// run in parallel during the poll.
pub struct PollMakerTask {
  client: OfferSyncClient,
  address: String,
}

impl Task for PollMakerTask {
  type Output = openswap::taker::offers::MakerOfferCandidate;
  type JsValue = MakerOfferCandidate;

  fn compute(&mut self) -> Result<Self::Output> {
    let parsed = MakerAddress::try_from(self.address.clone())
      .map_err(|e| napi::Error::from_reason(format!("Invalid maker address: {}", e)))?;
    self
      .client
      .poll_maker(parsed)
      .map_err(|e| napi::Error::from_reason(format!("Poll maker error: {:?}", e)))
  }

  fn resolve(&mut self, _env: Env, output: Self::Output) -> Result<Self::JsValue> {
    Ok(MakerOfferCandidate::from(output))
  }
}

#[napi]
#[allow(clippy::too_many_arguments)]
impl Taker {
  #[napi(constructor)]
  pub fn init(
    data_dir: Option<String>,
    wallet_file_name: Option<String>,
    rpc_config: Option<RpcConfig>,
    // _behavior: Option<TakerBehavior>,
    control_port: Option<u16>,
    tor_auth_password: Option<String>,
    zmq_addr: String,
    password: Option<String>,
    backend_config: Option<BackendConfig>,
    check_blocklist: Option<bool>,
    ldk_server: Option<LdkServerConfig>,
  ) -> Result<Self> {
    let data_dir = data_dir.map(PathBuf::from);
    let backend = match backend_config {
      Some(config) => OpenswapBackendConfig::try_from(config)?,
      None => OpenswapBackendConfig::CoreRpc(
        rpc_config
          .map(|cfg| cfg.into_core_rpc_config(zmq_addr.clone()))
          .unwrap_or_else(|| OpenswapCoreRpcConfig {
            zmq_addr: zmq_addr.clone(),
            ..OpenswapCoreRpcConfig::default()
          }),
      ),
    };

    let mut init_config = TakerInitConfig {
      data_dir,
      wallet_name: wallet_file_name.unwrap_or_else(|| "taker-wallet".to_string()),
      backend,
      control_port,
      tor_auth_password,
      socks_port: 9050,
      check_blocklist,
      password,
      connection_type: ConnectionType::Tor,
      ..TakerInitConfig::default()
    };
    configure_ldk(&mut init_config, ldk_server)
      .map_err(|error| napi::Error::from_reason(format!("Load taker config: {error}")))?;

    let taker = OpenswapTaker::init(init_config)
      .map_err(|e| napi::Error::from_reason(format!("Init error: {:?}", e)))?;

    let offer_sync = taker.offer_sync_client();

    Ok(Self {
      inner: Arc::new(Mutex::new(taker)),
      offer_sync,
    })
  }

  #[napi]
  pub fn setup_logging(data_dir: Option<String>, level: String) -> Result<()> {
    let path = data_dir.map(PathBuf::from);

    let log_level = match level.to_lowercase().as_str() {
      "trace" => log::LevelFilter::Trace,
      "debug" => log::LevelFilter::Debug,
      "info" => log::LevelFilter::Info,
      "warn" => log::LevelFilter::Warn,
      "error" => log::LevelFilter::Error,
      "off" => log::LevelFilter::Off,
      _ => log::LevelFilter::Info,
    };

    openswap::utill::setup_taker_logger(log_level, false, path);
    Ok(())
  }

  #[napi]
  pub fn init_native_logging() {
    // For full backtrace panics
    console_error_panic_hook::set_once();
    // This makes ALL log:: macros from any crate go to the JS console
    console_log::init_with_level(log::Level::Trace).expect("Failed to initialize console_log");
    log::info!("Rust logging → Electron console is ready!");
  }

  #[napi]
  pub fn prepare_openswap(&self, swap_params: SwapParams) -> Result<String> {
    let params = OpenswapSwapParams::try_from(swap_params)?;
    let mut taker = self
      .inner
      .lock()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire taker lock: {}", e)))?;
    let summary = taker
      .prepare_swap(params)
      .map_err(|e| napi::Error::from_reason(format!("Prepare openswap error: {:?}", e)))?;
    Ok(summary.swap_id)
  }

  #[napi]
  pub fn start_openswap(&self, swap_id: String) -> Result<SwapReport> {
    let mut taker = self
      .inner
      .lock()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire taker lock: {}", e)))?;
    let report = taker
      .start_swap(&swap_id)
      .map_err(|e| napi::Error::from_reason(format!("Start openswap error: {:?}", e)))?;
    Ok(SwapReport::from(report))
  }

  /// Pays on-chain BTC and receives Lightning balance through one maker.
  #[napi]
  pub fn lightning_swap_in(&self, params: LnSwapParams) -> Result<LnSwapReport> {
    let params = params.try_into()?;
    self
      .lock_taker()?
      .lightning_swap_in(params)
      .map(Into::into)
      .map_err(lightning_error)
  }

  /// Pays Lightning balance and receives on-chain BTC through one maker.
  #[napi]
  pub fn lightning_swap_out(&self, params: LnSwapParams) -> Result<LnSwapReport> {
    let params = params.try_into()?;
    self
      .lock_taker()?
      .lightning_swap_out(params)
      .map(Into::into)
      .map_err(lightning_error)
  }

  /// Pays and receives on-chain BTC, with two makers settling over Lightning.
  #[napi]
  pub fn lightning_swap_routed(&self, params: LnRoutedSwapParams) -> Result<LnRoutedSwapReport> {
    let params = params.try_into()?;
    self
      .lock_taker()?
      .lightning_swap_routed(params)
      .map(Into::into)
      .map_err(lightning_error)
  }

  /// Lists outstanding Lightning swap records in the loaded wallet.
  #[napi]
  pub fn list_lightning_swaps(&self) -> Result<Vec<LnSwapStatus>> {
    let statuses = self
      .lock_taker()?
      .list_lightning_swaps()
      .map_err(lightning_error)?;
    Ok(statuses.into_iter().map(Into::into).collect())
  }

  /// Lists outstanding Lightning swaps from a wallet file without starting a taker.
  #[napi]
  pub fn list_lightning_swaps_from_file(
    wallet_path: String,
    wallet_password: String,
  ) -> Result<Vec<LnSwapStatus>> {
    let statuses = OpenswapTaker::list_lightning_swaps_from_file(
      Path::new(&wallet_path),
      Zeroizing::new(wallet_password),
    )
    .map_err(lightning_error)?;
    Ok(statuses.into_iter().map(Into::into).collect())
  }

  /// Runs recovery for outstanding Lightning swaps and returns the per-record outcomes.
  #[napi]
  pub fn recover_lightning_swaps(&self) -> Result<Vec<String>> {
    self
      .lock_taker()?
      .recover_lightning_swaps()
      .map_err(lightning_error)
  }

  #[napi]
  pub fn sync_offerbook_and_wait(&self) -> Result<()> {
    let taker = self
      .inner
      .lock()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire taker lock: {}", e)))?;
    taker
      .sync_offerbook_and_wait()
      .map_err(|e| napi::Error::from_reason(format!("Offerbook sync error: {:?}", e)))
  }

  /// Async variant of `sync_offerbook_and_wait`. Runs the blocking sync on
  /// libuv's worker pool and returns a Promise that resolves when the cycle
  /// completes. Does NOT hold the inner Taker Mutex, so other Taker methods
  /// (getBalance, listUnspent, etc.) remain callable in parallel during the
  /// sync. Removes the need for a separate Node `worker_thread`.
  #[napi(ts_return_type = "Promise<void>")]
  pub fn sync_offerbook_and_wait_async(&self) -> AsyncTask<SyncOfferbookTask> {
    AsyncTask::new(SyncOfferbookTask {
      client: self.offer_sync.clone(),
    })
  }

  /// Trigger a single-maker offer fetch + fidelity verification cycle on demand.
  /// Routes through the cloned `OfferSyncClient`, so it does NOT hold the inner
  /// Taker Mutex — safe to call concurrently with other Taker methods.
  /// Returns the maker's final state after the poll.
  #[napi(ts_return_type = "Promise<MakerOfferCandidate>")]
  pub fn poll_maker_async(&self, address: String) -> AsyncTask<PollMakerTask> {
    AsyncTask::new(PollMakerTask {
      client: self.offer_sync.clone(),
      address,
    })
  }

  /// Remove a maker from the offerbook by address. Persists to disk.
  /// Returns `true` if a matching entry was removed, `false` otherwise.
  #[napi]
  pub fn remove_maker(&self, address: String) -> Result<bool> {
    let taker = self
      .inner
      .lock()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire taker lock: {}", e)))?;
    taker
      .remove_maker(address)
      .map_err(|e| napi::Error::from_reason(format!("Remove maker error: {:?}", e)))
  }

  #[napi]
  pub fn get_transactions(
    &self,
    count: Option<u32>,
    skip: Option<u32>,
  ) -> Result<Vec<ListTransactionResult>> {
    let taker = self
      .inner
      .lock()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire taker lock: {}", e)))?;
    let wallet = taker
      .get_wallet()
      .read()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire wallet lock: {}", e)))?;
    let txns = wallet
      .get_transactions(count.map(|c| c as usize), skip.map(|s| s as usize))
      .map_err(|error| napi::Error::from_reason(format!("Get transactions error: {error}")))?;

    Ok(
      txns
        .into_iter()
        .map(|tx| ListTransactionResult {
          info: {
            WalletTxInfo {
              confirmations: tx.info.confirmations,
              blockhash: tx.info.blockhash.map(|h| h.to_string()),
              blockindex: tx.info.blockindex.map(|i| i as u32),
              blocktime: tx.info.blocktime.map(|t| t as i64),
              blockheight: tx.info.blockheight,
              txid: Txid {
                value: tx.info.txid.to_string(),
              },
              time: tx.info.time as i64,
              timereceived: tx.info.timereceived as i64,
              bip125_replaceable: format!("{:?}", tx.info.bip125_replaceable),
              wallet_conflicts: tx
                .info
                .wallet_conflicts
                .into_iter()
                .map(|txid| Txid {
                  value: txid.to_string(),
                })
                .collect(),
            }
          },
          detail: {
            GetTransactionResultDetail {
              address: tx.detail.address.map(|addr| Address {
                address: addr.assume_checked().to_string(),
              }),
              category: format!("{:?}", tx.detail.category),
              amount: SignedAmountSats {
                sats: tx.detail.amount.to_sat(),
              },
              label: tx.detail.label,
              vout: tx.detail.vout,
              fee: tx.detail.fee.map(|f| SignedAmountSats { sats: f.to_sat() }),
              abandoned: tx.detail.abandoned,
            }
          },
          trusted: tx.trusted,
          comment: tx.comment,
        })
        .collect(),
    )
  }

  #[napi]
  pub fn get_next_internal_addresses(
    &self,
    count: u32,
    address_type: AddressType,
  ) -> Result<Vec<Address>> {
    let cs_address_type = csAddressType::try_from(address_type)?;
    let taker = self
      .inner
      .lock()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire taker lock: {}", e)))?;
    let mut wallet = taker
      .get_wallet()
      .write()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire wallet lock: {}", e)))?;
    let wallet = &mut *wallet;
    let internal_addresses = wallet
      .get_next_internal_addresses(count, cs_address_type)
      .map_err(|error| {
        napi::Error::from_reason(format!("Get internal addresses error: {error}"))
      })?;
    Ok(internal_addresses.into_iter().map(Address::from).collect())
  }

  #[napi]
  pub fn get_next_external_address(&mut self, address_type: AddressType) -> Result<Address> {
    let cs_address_type = csAddressType::try_from(address_type)?;
    let taker = self
      .inner
      .lock()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire taker lock: {}", e)))?;
    let mut wallet = taker
      .get_wallet()
      .write()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire wallet lock: {}", e)))?;
    let external_address = wallet
      .get_next_external_address(cs_address_type)
      .map_err(|error| {
        napi::Error::from_reason(format!("Get next external address error: {error}"))
      })?;
    Ok(Address::from(external_address))
  }

  // Get Name of the Wallet
  #[napi]
  pub fn get_name(&self) -> Result<String> {
    let taker = self
      .inner
      .lock()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire taker lock: {}", e)))?;
    let wallet = taker
      .get_wallet()
      .read()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire wallet lock: {}", e)))?;
    Ok(wallet.get_name().to_string())
  }

  #[napi]
  pub fn list_all_utxo_spend_info(&self) -> Result<Vec<(ListUnspentResultEntry, UtxoSpendInfo)>> {
    let taker = self
      .inner
      .lock()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire taker lock: {}", e)))?;
    let wallet = taker
      .get_wallet()
      .read()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire wallet lock: {}", e)))?;
    let entries = wallet.list_all_utxo_spend_info();
    Ok(
      entries
        .into_iter()
        .map(|(cs_utxo, cs_info)| {
          let utxo = ListUnspentResultEntry {
            txid: Txid::from(cs_utxo.txid),
            vout: cs_utxo.vout,
            address: cs_utxo
              .address
              .as_ref()
              .map(|a| a.clone().assume_checked().to_string()),
            label: cs_utxo.label.clone(),
            script_pub_key: ScriptBuf::from(cs_utxo.script_pub_key.clone()),
            amount: Amount::from(cs_utxo.amount),
            confirmations: cs_utxo.confirmations,
            redeem_script: cs_utxo.redeem_script.clone().map(ScriptBuf::from),
            witness_script: cs_utxo.witness_script.clone().map(ScriptBuf::from),
            spendable: cs_utxo.spendable,
            solvable: cs_utxo.solvable,
            desc: cs_utxo.descriptor.clone(),
            safe: cs_utxo.safe,
          };
          let spend_info = match cs_info {
            csUtxoSpendInfo::SeedCoin {
              path,
              input_value,
              address_type: _,
            } => UtxoSpendInfo {
              spend_type: "SeedCoin".to_string(),
              path: Some(path.to_string()),
              multisig_redeemscript: None,
              input_value: Some(Amount::from(input_value)),
              index: None,
            },
            csUtxoSpendInfo::IncomingSwapCoin {
              multisig_redeemscript,
            } => UtxoSpendInfo {
              spend_type: "IncomingSwapCoin".to_string(),
              path: None,
              multisig_redeemscript: Some(ScriptBuf::from(multisig_redeemscript.clone())),
              input_value: None,
              index: None,
            },
            csUtxoSpendInfo::OutgoingSwapCoin {
              multisig_redeemscript,
            } => UtxoSpendInfo {
              spend_type: "OutgoingSwapCoin".to_string(),
              path: None,
              multisig_redeemscript: Some(ScriptBuf::from(multisig_redeemscript.clone())),
              input_value: None,
              index: None,
            },
            csUtxoSpendInfo::TimelockContract {
              swapcoin_multisig_redeemscript,
              input_value,
            } => UtxoSpendInfo {
              spend_type: "TimelockContract".to_string(),
              path: None,
              multisig_redeemscript: Some(ScriptBuf::from(swapcoin_multisig_redeemscript.clone())),
              input_value: Some(Amount::from(input_value)),
              index: None,
            },
            csUtxoSpendInfo::HashlockContract {
              swapcoin_multisig_redeemscript,
              input_value,
            } => UtxoSpendInfo {
              spend_type: "HashlockContract".to_string(),
              path: None,
              multisig_redeemscript: Some(ScriptBuf::from(swapcoin_multisig_redeemscript.clone())),
              input_value: Some(Amount::from(input_value)),
              index: None,
            },
            csUtxoSpendInfo::FidelityBondCoin { index, input_value } => UtxoSpendInfo {
              spend_type: "FidelityBondCoin".to_string(),
              path: None,
              multisig_redeemscript: None,
              input_value: Some(Amount::from(input_value)),
              index: Some(index),
            },
            csUtxoSpendInfo::SweptCoin {
              path,
              input_value,
              address_type: _,
            } => UtxoSpendInfo {
              spend_type: "SweptCoin".to_string(),
              path: Some(path.to_string()),
              multisig_redeemscript: None,
              input_value: Some(Amount::from(input_value)),
              index: None,
            },
          };
          (utxo, spend_info)
        })
        .collect(),
    )
  }

  #[napi]
  pub fn backup(
    &self,
    destination_path: String,
    password: String,
    wallet_password: Option<String>,
  ) -> Result<()> {
    let taker = self
      .inner
      .lock()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire taker lock: {}", e)))?;
    taker
      .get_wallet()
      .write()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire wallet lock: {}", e)))?
      .backup_wallet_gui_app(destination_path, Some(password), wallet_password)
      .map_err(|error| napi::Error::from_reason(format!("Backup error: {error}")))?;

    Ok(())
  }

  /// Restores a wallet from an encrypted backup file on a Bitcoin Core RPC backend.
  /// Throws if the restore fails, for example on a wrong password or an unreachable node.
  #[napi]
  pub fn restore_wallet_gui_app(
    data_dir: Option<String>,
    wallet_file_name: Option<String>,
    rpc_config: RpcConfig,
    backup_file: String,
    password: Option<String>,
  ) -> Result<()> {
    ffi::restore_wallet_from_backup_gui_app(
      data_dir.map(PathBuf::from),
      wallet_file_name,
      OpenswapBackendConfig::CoreRpc(rpc_config.into()),
      backup_file.into(),
      password,
      csRestoreOptions::default(),
    )
    .map_err(|error| napi::Error::from_reason(format!("Restore error: {error}")))
  }

  /// Restores a wallet from an encrypted backup file on a Bitcoin Core or Electrum backend.
  /// The backup password also becomes the restored wallet's password.
  /// Throws if the restore fails.
  #[napi]
  pub fn restore_wallet_from_backup(
    data_dir: Option<String>,
    wallet_file_name: Option<String>,
    backend_config: BackendConfig,
    backup_file: String,
    password: String,
    options: Option<RestoreOptions>,
  ) -> Result<()> {
    let options = options
      .map(csRestoreOptions::try_from)
      .transpose()?
      .unwrap_or_default();
    ffi::restore_wallet_from_backup_gui_app(
      data_dir.map(PathBuf::from),
      wallet_file_name,
      OpenswapBackendConfig::try_from(backend_config)?,
      backup_file.into(),
      Some(password),
      options,
    )
    .map_err(|error| napi::Error::from_reason(format!("Restore error: {error}")))
  }

  /// Restores a wallet from a BIP39 seed phrase. Refuses to overwrite an existing wallet.
  /// Open swaps cannot be recovered from a seed phrase. Throws if the restore fails.
  #[napi]
  pub fn restore_wallet_from_seed_phrase(
    data_dir: Option<String>,
    wallet_file_name: String,
    backend_config: BackendConfig,
    phrase: String,
    password: String,
    options: Option<RestoreOptions>,
  ) -> Result<()> {
    let options = options
      .map(csRestoreOptions::try_from)
      .transpose()?
      .unwrap_or_default();
    ffi::restore_wallet_from_mnemonic_gui_app(
      data_dir.map(PathBuf::from),
      wallet_file_name,
      OpenswapBackendConfig::try_from(backend_config)?,
      phrase,
      Some(password),
      options,
    )
    .map_err(|error| napi::Error::from_reason(format!("Restore error: {error}")))
  }

  /// Checks the words and checksum of a seed phrase without touching any wallet.
  #[napi]
  pub fn validate_seed_phrase(phrase: String) -> Result<()> {
    Wallet::validate_mnemonic(&phrase)
      .map_err(|error| napi::Error::from_reason(format!("Invalid seed phrase: {error}")))
  }

  /// Returns the wallet's seed phrase so the app can show it to the user.
  /// Needs the current wallet password on every call. Show it once, then drop it.
  /// Never log or store it.
  #[napi]
  pub fn get_seed_phrase(&self, wallet_password: String) -> Result<String> {
    let taker = self
      .inner
      .lock()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire taker lock: {}", e)))?;
    let wallet = taker
      .get_wallet()
      .read()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire wallet lock: {}", e)))?;
    let phrase = wallet
      .get_wallet_mnemonic_gui_app(Some(wallet_password))
      .map_err(|error| napi::Error::from_reason(format!("Get seed phrase error: {error}")))?;
    Ok(String::clone(&phrase))
  }

  /// Records that the user wrote the seed phrase down. Call it after showing the
  /// phrase and checking a few re-typed words.
  #[napi]
  pub fn confirm_seed_backup(&self, wallet_password: String) -> Result<()> {
    let taker = self
      .inner
      .lock()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire taker lock: {}", e)))?;
    let result = taker
      .get_wallet()
      .write()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire wallet lock: {}", e)))?
      .confirm_seed_backup_gui_app(Some(wallet_password))
      .map_err(|error| napi::Error::from_reason(format!("Confirm seed backup error: {error}")));
    result
  }

  /// Stores the user's original seed phrase in a wallet that has none.
  /// The phrase must match this wallet's keys. A stored phrase is never replaced.
  #[napi]
  pub fn attach_seed_phrase(&self, wallet_password: String, phrase: String) -> Result<()> {
    let taker = self
      .inner
      .lock()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire taker lock: {}", e)))?;
    let result = taker
      .get_wallet()
      .write()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire wallet lock: {}", e)))?
      .attach_wallet_mnemonic_gui_app(Some(wallet_password), phrase)
      .map_err(|error| napi::Error::from_reason(format!("Attach seed phrase error: {error}")));
    result
  }

  /// Returns true once the user has confirmed writing the seed phrase down.
  #[napi]
  pub fn is_seed_backed_up(&self) -> Result<bool> {
    let taker = self
      .inner
      .lock()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire taker lock: {}", e)))?;
    let wallet = taker
      .get_wallet()
      .read()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire wallet lock: {}", e)))?;
    Ok(wallet.seed_backed_up())
  }

  #[napi]
  pub fn lock_unspendable_utxos(&self) -> Result<()> {
    let taker = self
      .inner
      .lock()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire taker lock: {}", e)))?;
    taker
      .get_wallet()
      .write()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire wallet lock: {}", e)))?
      .lock_unspendable_utxos()
      .map_err(|error| napi::Error::from_reason(format!("Lock error: {error}")))?;
    Ok(())
  }

  #[napi]
  pub fn send_to_address(
    &mut self,
    address: String,
    amount: i64,
    fee_rate: Option<f64>,
    manually_selected_outpoints: Option<Vec<OutPoint>>,
  ) -> Result<Txid> {
    let amount = checked_satoshi_amount(amount)?;
    let manually_selected_outpoints = manually_selected_outpoints
      .map(|outpoints| {
        outpoints
          .into_iter()
          .map(|outpoint| {
            let txid = csTxid::from_str(&outpoint.txid)
              .map_err(|error| napi::Error::from_reason(format!("Invalid txid: {error}")))?;
            Ok(BitcoinOutPoint::new(txid, outpoint.vout))
          })
          .collect::<Result<Vec<_>, _>>()
      })
      .transpose()?;
    let taker = self
      .inner
      .lock()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire taker lock: {}", e)))?;
    let txid = taker
      .get_wallet()
      .write()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire wallet lock: {}", e)))?
      .send_to_address(amount, address, fee_rate, manually_selected_outpoints)
      .map_err(|error| napi::Error::from_reason(format!("Send to address error: {error}")))?;
    Ok(txid.into())
  }

  /// Get wallet balances
  #[napi]
  pub fn get_balances(&self) -> Result<Balances> {
    let taker = self
      .inner
      .lock()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire taker lock: {}", e)))?;
    let wallet = taker
      .get_wallet()
      .read()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire wallet lock: {}", e)))?;
    let balances = wallet
      .get_balances()
      .map_err(|error| napi::Error::from_reason(format!("Get balances error: {error}")))?;
    Ok(Balances::from(balances))
  }

  #[napi]
  pub fn sync_and_save(&mut self) -> Result<()> {
    let taker = self
      .inner
      .lock()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire taker lock: {}", e)))?;
    taker
      .get_wallet()
      .write()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire wallet lock: {}", e)))?
      .sync_and_save(&AtomicBool::new(false))
      .map_err(|error| napi::Error::from_reason(format!("Sync wallet error: {error}")))?;
    Ok(())
  }

  #[napi]
  pub fn display_offer(&self, maker_offer: Offer) -> Result<String> {
    let offer_json = serde_json::json!({
        "base_fee": maker_offer.base_fee,
        "amount_relative_fee_pct": maker_offer.amount_relative_fee_pct,
        "time_relative_fee_pct": maker_offer.time_relative_fee_pct,
        "required_confirms": maker_offer.required_confirms,
        "minimum_locktime": maker_offer.minimum_locktime,
        "max_size": maker_offer.max_size,
        "min_size": maker_offer.min_size,
        // "tweakable_point": maker_offer.tweakable_point,
        // "fidelity": maker_offer.fidelity
    });

    serde_json::to_string_pretty(&offer_json)
      .map_err(|error| napi::Error::from_reason(format!("Failed to serialize offer: {error}")))
  }

  /// Recover from a failed swap
  #[napi]
  pub fn recover_active_swap(&mut self) -> Result<()> {
    let mut taker = self
      .inner
      .lock()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire taker lock: {}", e)))?;
    taker
      .recover_active_swap()
      .map_err(|e| napi::Error::from_reason(format!("Recover error: {:?}", e)))?;
    Ok(())
  }

  #[napi]
  pub fn fetch_all_makers(&self) -> Result<Vec<String>> {
    let taker = self
      .inner
      .lock()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire taker lock: {}", e)))?;

    let offerbook = taker
      .fetch_offers()
      .map_err(|e| napi::Error::from_reason(format!("Fetch offers error: {:?}", e)))?;
    let all_makers = offerbook.all_makers();

    let addresses = all_makers
      .into_iter()
      .map(|maker| maker.address.to_string())
      .collect();

    Ok(addresses)
  }

  #[napi]
  pub fn fetch_offers(&self) -> Result<OfferBook> {
    let taker = self
      .inner
      .lock()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire taker lock: {}", e)))?;

    let offerbook = taker
      .fetch_offers()
      .map_err(|e| napi::Error::from_reason(format!("Fetch offers error: {:?}", e)))?;

    Ok(OfferBook::from(&offerbook))
  }

  #[napi]
  pub fn is_wallet_encrypted(wallet_path: String) -> Result<bool> {
    let path = PathBuf::from(wallet_path);

    openswap::wallet::Wallet::is_wallet_encrypted(&path).map_err(|error| {
      napi::Error::from_reason(format!("Failed to check wallet encryption: {error}"))
    })
  }

  #[napi]
  pub fn verify_deniability(&self, swap_id: String) -> Result<bool> {
    let taker = self
      .inner
      .lock()
      .map_err(|e| napi::Error::from_reason(format!("Failed to acquire taker lock: {}", e)))?;

    let is_deniable = taker.verify_deniability(&swap_id).map_err(|error| {
      napi::Error::from_reason(format!("Deniability verification error: {error}"))
    })?;

    Ok(is_deniable)
  }
}
