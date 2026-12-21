# Integrate Lightning swaps into an app

Lightning swap methods ship with the standard OpenSwap FFI builds. Use the build instructions for your binding to rebuild the native library and regenerate its language bindings together. Both Rust crates use OpenSwap revision `5551caeb`. [Build instructions](../README.md#build-workflow) · [Upstream revision](https://github.com/citadel-foss/openswap/commit/5551caebf8d96141873d1d63b4f523346964fb21)

## Choose a swap direction

| Operation | The taker pays | The taker receives | Taker's LDK Server |
| --- | --- | --- | --- |
| Swap in | On-chain BTC from the OpenSwap wallet | Lightning balance in its own LDK Server | Required |
| Swap out | Lightning balance from its own LDK Server | On-chain BTC in the OpenSwap wallet | Required |
| Routed swap | On-chain BTC from the OpenSwap wallet | On-chain BTC in the OpenSwap wallet via two makers | None required |

The taker creates and pays the protocol's hold invoices internally. The app supplies a satoshi amount and may select makers. Swap-in requires inbound liquidity at the taker's Lightning node. Swap-out requires outbound liquidity for the payment, maker fee, and Lightning routing fees. Swap-in and routed swaps require spendable on-chain funds for the requested amount, maker fees, and funding transaction fees. For on-chain payouts, the claim transaction also pays a miner fee.

## Set up the taker and its nodes

1. Initialize one taker for the app's wallet with the same Bitcoin backend and Tor connection used for on-chain OpenSwap. Use a stable data directory, wallet name, and wallet passphrase. For Bitcoin Core, pass an RPC endpoint such as `127.0.0.1:18443`. Core requires version 22 or later, `txindex=1`, and `zmqpubrawtx` and `zmqpubrawblock` on the same endpoint. The FFI also accepts the existing `http://host:port` form. For Electrum, pass an Electrum backend configuration pointed at the same Bitcoin network as the makers.
2. For swap-in or swap-out, run LDK Server on that network. Configure the endpoint as `host:port` with TLS, the raw API key **file path** (`<ldk-data-dir>/<network>/api_key`), and the TLS certificate file path (`<ldk-data-dir>/tls.crt`). The app's native process must be able to reach the endpoint and read the credential files. Keep the API key in private app storage. Use the compatible LDK Server setup when operating makers that serve swap-outs. [Upstream LDK Server setup and maker requirements](https://github.com/citadel-foss/openswap/blob/5551caebf8d96141873d1d63b4f523346964fb21/docs/lightning.md#the-lightning-backend-ldk-server)
3. Pass the settings in `LdkServerConfig` or put them in `<taker-data-dir>/config.toml`. The bindings reuse saved settings on the next initialization. An explicit endpoint and key path override saved values. An omitted TLS certificate uses the saved certificate path, then LDK Server's default location if no path is saved. Startup checks connectivity. If startup succeeds but a direct swap reports `no lightning backend configured`, check the startup log, credentials, certificate, and endpoint, then reinitialize the taker.
4. Sync the wallet and run an offerbook sync before selecting makers. The offerbook can contain both on-chain and Lightning-capable makers. Use the optional Lightning terms on an offer and the maker's state to populate an app's picker. Treat advertised terms as estimates. OpenSwap validates the current offer and fee when the swap runs.

```ini
# <taker-data-dir>/config.toml
ldk_server_url = 127.0.0.1:3536
ldk_api_key_path = /path/to/ldk/regtest/api_key
ldk_tls_cert_path = /path/to/ldk/tls.crt
```

## Start a swap

Use `LnSwapParams` for either direct direction. Use `LnRoutedSwapParams` for a routed swap.

| Input | How to use it |
| --- | --- |
| `amount_sat` | Requested amount in whole satoshis. In a swap-out or routed swap this is the on-chain payout amount before the claim transaction fee. |
| `maker_address` | Optional maker for a direct swap. Omit to let the taker select a suitable maker from its offerbook. |
| `first_maker`, `second_maker` | Optional addresses for two distinct makers. OpenSwap selects an eligible maker from the offerbook for each omitted address. The first must serve swap-ins and cover the payout plus the second maker's fee. The second must serve swap-outs. |
| `min_confirmations` | Funding confirmations to wait for on each HTLC. Defaults to **1**. |
| `locktime` | Optional refund delay in blocks. The default is derived from the invoice for swap-in and is 144 blocks for swap-out or the second routed hop. The first routed hop gets a longer window automatically. |

An offer's `lightning` field provides `swap_in`, `swap_out`, `min_size`, `max_swap_in`, `max_swap_out`, `base_fee`, and `amount_relative_fee_pct`. Direction limits and the minimum size are in satoshis. OpenSwap validates the maker's live offer during the swap. Run the swap call on a worker or background thread because it may wait for Lightning payment events and block confirmations.

### Node.js and TypeScript

Use package `openswap-napi`. Run this flow in a Node.js worker or Electron utility process if the application needs its main event loop free. Instantiate the taker inside that worker and keep it there for subsequent calls.

```typescript
import { Taker, type LdkServerConfig } from 'openswap-napi'

type SwapRequest =
  | { direction: 'in' | 'out'; amountSat: number; makerAddress?: string }
  | { direction: 'routed'; amountSat: number; firstMaker?: string; secondMaker?: string }

export async function openTaker(dataDir: string, walletPassword: string, ldk?: LdkServerConfig) {
  const taker = new Taker(
    dataDir,
    'app-wallet',
    { url: '127.0.0.1:18443', username: 'rpc-user', password: 'rpc-password', walletName: 'app-wallet' },
    9051,
    'tor-control-password',
    'tcp://127.0.0.1:28332',
    walletPassword,
    undefined,
    undefined,
    ldk,
  )
  taker.syncAndSave()
  await taker.syncOfferbookAndWaitAsync()
  return taker
}

export function swap(taker: Taker, request: SwapRequest) {
  const { amountSat } = request
  if (!Number.isSafeInteger(amountSat) || amountSat <= 0) {
    throw new RangeError('Enter a positive amount in satoshis')
  }
  switch (request.direction) {
    case 'in':
      return taker.lightningSwapIn({ amountSat, makerAddress: request.makerAddress })
    case 'out':
      return taker.lightningSwapOut({ amountSat, makerAddress: request.makerAddress })
    case 'routed':
      return taker.lightningSwapRouted({
        amountSat,
        firstMaker: request.firstMaker,
        secondMaker: request.secondMaker,
      })
  }
}

// Supply this object as openTaker's third argument for direct swaps.
export const ldkServer: LdkServerConfig = {
  serverUrl: '127.0.0.1:3536',
  apiKeyPath: '/path/to/ldk/regtest/api_key',
  tlsCertPath: '/path/to/ldk/tls.crt',
}
```

Use `taker.fetchOffers().makers` to build a picker. In a Node app, filter by `maker.state.stateType === 'Good'` and inspect `maker.offer?.lightning`. Pass the selected `maker.address.address` as `makerAddress` for a direct swap or `firstMaker` and `secondMaker` for a routed swap. Sync again after updating the maker list. `pollMakerAsync(address)` refreshes one known maker.

### Python

```python
import openswap

# Initialize on a worker thread if using a UI or asyncio event loop.
def open_taker(data_dir, wallet_password, ldk_server=None):
    taker = openswap.Taker.init(
        data_dir=data_dir,
        wallet_file_name="app-wallet",
        rpc_config=openswap.RpcConfig(
            url="127.0.0.1:18443",
            username="rpc-user",
            password="rpc-password",
            wallet_name="app-wallet",
        ),
        control_port=9051,
        tor_auth_password="tor-control-password",
        zmq_addr="tcp://127.0.0.1:28332",
        password=wallet_password,
        nostr_relays=None,
        backend_config=None,
        ldk_server=ldk_server,
    )
    taker.sync_and_save()
    taker.sync_offerbook_and_wait()
    return taker


def swap_out(taker, amount_sat):
    return taker.lightning_swap_out(openswap.LnSwapParams(amount_sat=amount_sat))


# Pass this as open_taker's third argument for direct swaps.
ldk = openswap.LdkServerConfig(
    server_url="127.0.0.1:3536",
    api_key_path="/path/to/ldk/regtest/api_key",
    tls_cert_path="/path/to/ldk/tls.crt",
)
```

For a routed Python call with automatic maker selection, use `taker.lightning_swap_routed(openswap.LnRoutedSwapParams(amount_sat=100_000))`. You can also pass `first_maker` or `second_maker` to choose a maker for either hop. For swap-in, use `lightning_swap_in` with `LnSwapParams`.

### Other bindings

| Binding | Swap-in call on an initialized taker | Read pending records directly from disk |
| --- | --- | --- |
| Node.js | `taker.lightningSwapIn({ amountSat: 100_000 })` | `Taker.listLightningSwapsFromFile(path, password)` |
| React Native | `await taker.lightningSwapIn(LnSwapParams.create({ amountSat: 100_000n }))` | `await OpenswapTaker.listLightningSwapsFromFile(path, password)` |
| Python | `taker.lightning_swap_in(openswap.LnSwapParams(amount_sat=100_000))` | `openswap.list_lightning_swaps_from_file(path, password)` |
| Kotlin | `taker.lightningSwapIn(LnSwapParams(amountSat = 100_000uL))` | `listLightningSwapsFromFile(path, password)` |
| Swift | `try taker.lightningSwapIn(params: LnSwapParams(amountSat: 100_000))` | `try listLightningSwapsFromFile(walletPath: path, walletPassword: password)` |
| Ruby | `taker.lightning_swap_in(Openswap::LnSwapParams.new(amount_sat: 100_000))` | `Openswap.list_lightning_swaps_from_file(path, password)` |
| C# | `taker.LightningSwapIn(new LnSwapParams(AmountSat: 100_000))` | `OpenswapClient.ListLightningSwapsFromFile(path, password)` |

Kotlin, Swift, and Ruby take the LDK options through their generated `Taker.init`. C# takes them through `OpenswapClient.Init(ldkServer: ...)` alongside its required `zmqAddr`. Import the C# record types from `Openswap.Native` and use `taker.FetchOffers()` or `taker.PollMaker(address)` for Lightning offer details.

React Native takes the options through `OpenswapTaker.init({ ..., ldkServer })`. Import `LnSwapParams` and `LnRoutedSwapParams` from the React Native package and use `.create` to apply the defaults. Use `taker.fetchOffers()` or `taker.pollMaker(address)` for Lightning offer details.

In native mobile or .NET apps, run these calls on a worker such as Kotlin's `Dispatchers.IO` or .NET's `Task.Run`. The React Native wrapper returns promises but calls synchronous JSI bindings, so a Lightning swap can block the JavaScript thread. Interactive React Native apps that need a responsive UI during a swap need a native background integration using the Kotlin or Swift binding.

## Read reports and handle an interrupted swap

- Direct swaps return `LnSwapReport` with the payment hash as `swap_id`, selected maker, amount, maker fee, and HTLC funding outpoint. Swap-out also reports a claim transaction ID. Routed swaps return `LnRoutedSwapReport` with both makers, both fees, the reported sent and received amounts, the first hop's funding outpoint, and the second hop's claim transaction ID. The maker fee fields exclude miner and Lightning routing fees.
- An on-chain payout report can arrive with the claim still unconfirmed. Show the payout as pending until the chain confirms it. Recovery can replace a claim at a higher fee and change its transaction ID. Keep the swap ID for correlation.
- A timeout in the UI leaves the native swap running. After the call returns, or after reopening the wallet following an app restart, call `list_lightning_swaps` before submitting another swap. A routed swap can have records with `-in` and `-out` suffixes under the same payment hash. Pending records show the direction, refund locktime, known funding outpoint and value, and flags indicating whether recovery holds the preimage or maker authorization.
- Initialization attempts a recovery pass. Call `recover_lightning_swaps` again when monitoring a pending record, including after more blocks confirm. Recovery can claim, refund, rebroadcast, or replace a transaction. A refund may need to wait for its locktime. The method returns one human-readable outcome per record. If recovery throws, the error can include outcomes for other records it already tried. Refresh the pending list and check the wallet and chain before deciding what to show the user.
- To inspect pending records without starting a taker or triggering startup recovery, use `list_lightning_swaps_from_file` with the full path to the encrypted wallet and its passphrase. In the above example the path is `<taker-data-dir>/wallets/app-wallet`. Use the file-reading API for startup inspection or diagnostics. Taker calls use the same native lock, so an in-flight swap can delay other calls on that taker.

Keep the encrypted wallet file available until pending swaps resolve. It holds recovery data in addition to keys derived from the wallet seed. For backups, use the wallet backup API so the encrypted backup includes swap records.

Start integration testing on regtest with Lightning-enabled makers, a funded test wallet, and funded test channels for the directions you intend to offer. Exercise restart and recovery on the same wallet as well as the successful swap paths. The upstream Lightning documentation covers running the maker and LDK Server test setup. [OpenSwap Lightning testing and limitations](https://github.com/citadel-foss/openswap/blob/5551caebf8d96141873d1d63b4f523346964fb21/docs/lightning.md#current-limitations)
