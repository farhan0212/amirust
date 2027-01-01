# Referensi Formula AFL-like

AmiRust memakai DSL bergaya AmiBroker Formula Language (AFL). Ini **bukan** AFL penuh — lihat bagian Batasan di bawah. Formula digunakan untuk backtest single-symbol, portofolio, scan/explore, dan indikator.

---

## 1. Dasar bahasa

- **Nilai**: skalar (angka), boolean, string, series (array per bar), dan objek lokal.
- **Variabel**: `x = 10;` atau series `ma10 = MA(C, 10);`.
- **Assignment**: `=`, compound `+= -= *= /=`, `++`, `--`; assignment elemen `arr[i] = x`.
- **Indexing**: `arr[i]`.
- **Kontrol**: `if (kondisi) { ... } else { ... }`, `for (i = 0; i < 10; i++) { ... }`, `while (...) { ... }`, `break`, `continue`.
  - Kondisi harus skalar. Untuk kondisi array gunakan `IIf()` atau ternary `?:`.
- **Operator**: `+ - * / % ^`, perbandingan `== != < <= > >=`, logika `&& || !` (alias `AND OR NOT`), ternary `cond ? a : b`.
- **Komentar**: `// baris` dan `/* blok */`.
- **Fungsi pengguna**:
  ```text
  function Nama(a, b) {
      return a + b;
  }
  ```
  Scope lokal, rekursi maksimum 64.
- **String**: literal `"teks"`, perbandingan string.
- **Objek lokal**: `o.x = 1; o.f(o.x);` (fondasi Custom Backtester).
- **Error**: sintaks/runtime menyertakan `baris X, kolom Y`; ditampilkan langsung di editor UI.

### Series & waktu
`C/Close`, `O/Open`, `H/High`, `L/Low`, `V/Volume`, `BarCount`, `BarIndex()`, `LastValue(x)`,
`Year()`, `Month()`, `Day()`, `DayOfWeek()` (0=Minggu), `DateNum()`, `TimeNum()`.

### Indikator & utilitas
`MA/SMA`, `EMA`, `WMA`, `DEMA`, `TEMA`, `Wilders/SMMA`, `RSI`, `ATR`, `HHV`, `LLV`, `Ref`, `Cross/CrossUp/CrossDown`, `IIf`, `StdDev`, `MACD`, `MACDSignal`, `MACDHist`, `Sum`, `Cum`, `ROC`, `MOM`, `CCI`, `StochK`, `StochD`, `ADX`, `PlusDI`, `MinusDI`, `MFI`, `OBV`, `TRIX`, `WilliamsPercentR/WillR`, `BBandTop/BBandBot/BBandMid`, `DonchianTop/DonchianBot`, `ValueWhen`, `BarsSince`, `HighestSince`, `LowestSince`, `ExRem`, `Flip`.

Matematika: `Abs`, `Max`, `Min`, `Log`, `Log10`, `Exp`, `Sqrt`, `Pow`, `Floor`, `Ceil`, `Round`, `Sign`, `Sin`, `Cos`, `Tan`, `Between`, `IsNaN`.

---

## 2. Output sinyal & harga

Variabel standar:
- `Buy`, `Sell`, `Short`, `Cover` — boolean series.
- `PositionSize` — negatif = % ekuitas, positif = nominal IDR.
- `BuyPrice`, `SellPrice`, `ShortPrice`, `CoverPrice` — harga eksekusi per sisi (fallback ke timing engine bila kosong/NaN).
- `PositionScore` — skor kandidat di portofolio (tidak diisi = semua `1.0`, tie-break urutan universe).
- `ScaleIn`, `ScaleOut` — boolean series untuk scaling multi-leg (mode portofolio).
- `BuyOrderType`, `SellOrderType`, `ShortOrderType`, `CoverOrderType` (0=Market,1=Limit,2=Stop,3=StopLimit) + `BuyLimitPrice`/`BuyStopPrice` dst.
- Variabel lain otomatis digambar sebagai overlay chart.

### Optimasi
```text
fast = Optimize("fast", 10, 5, 25, 5);
slow = Param("slow", 30, 20, 80, 10);   // alias Optimize
```
Terdeteksi di dalam `function`, `if`, dan loop.

---

## 3. Direktif backtest

### `SetTradeDelays(buy, sell, short, cover)`
Jumlah bar delay sinyal. `0` = eksekusi di close bar sinyal; `≥1` = open/close bar target sesuai timing engine. Default mengikuti timing (`next_open`/`next_close` = 1, `same_close` = 0).

### `ApplyStop(...)`
```text
ApplyStop(stopType, stopMode, amount[, exitAtStop, volatile, reentryDelay, validFrom, validTo, activationFloor])
```
| Konstanta | Nilai |
|---|---|
| `stopTypeLoss`, `stopTypeProfit`, `stopTypeTrailing`, `stopTypeNBar` | 0, 1, 2, 3 |
| `stopModeDisable`, `stopModePercent`, `stopModePoint`, `stopModeBars` | 0, 1, 2, 3 |

- `amount` skalar atau array per-bar (mis. `2 * ATR(14)`); NaN/0 = nonaktif di bar itu.
- `exitAtStop`: `1` (default) cek High/Low, isi di level stop (gap → open); `0` cek close vs level, isi di close; `2` cek High/Low, isi di open bar berikutnya.
- `volatile`: `true` (default) evaluasi amount per bar; `false` kunci saat entry.
- `reentryDelay`: blokir entry baru N bar setelah stop kena.
- `validFrom`/`validTo`: offset bar dari entry (inklusif; 0 = tak dibatasi).
- `activationFloor`: persen/poin profit sebelum stop aktif (0 = sejak awal).
- Trailing bersifat ratchet: long `max(prev, extreme − d)`, short `min(prev, extreme + d)`.

### `SetStopPrecedence(...)`
Urutan evaluasi saat beberapa stop kena di bar sama. 4 argumen (`loss, profit, trailing, nbar`) atau 5 (+`ruin`); nilai kode tipe 0..4 atau kode alasan 2..6. Default: ruin → loss → profit → trailing → N-bar.

Kode alasan exit pada trade: `exit_reason_code`: 1 regular, 2 max loss, 3 profit target, 4 trailing, 5 N-bar, 6 ruin.

### `SetOption(...)` — whitelist
`"InitialEquity"`, `"RoundLotSize"`, `"MaxOpenPositions"` (hanya 1), `"AllowPositionShrinking"`, `"ActivateStopsImmediately"` (harus True), `"OrderType"` (0..3), `"TimeInForce"` (0=Day,1=GTC), `"MaxVolumePercent"`, `"MinFillQty"`, `"AllowPartialFills"`, `"MaxPendingBars"`.

Opsi lain ditolak dengan pesan jelas. Nilai efektif (`InitialEquity`, `RoundLotSize`) disimpan di manifest run.

Opsi eksekusi T2.2 (dapat diatur lewat direktif/formula/config): `PriceBoundChecking` (default false), `AllowSameBarExit`, `ReverseSignalForcesExit`, `HoldMinBars`, `HoldMinDays`, `MaxTraded`, `SettlementDelay`, `EarlyExitBars`, `EarlyExitDays`, `EarlyExitFee`, `DisableRuinStop`; serta `FuturesMode`, `AccountMargin`, `MarginDeposit`, `PointValue`, `TickSize`, `MinShares`, `MinPosValue`, `InterestRate`.

---

## 4. Multi-simbol (G12)

- `Foreign(symbol, field)` / `Foreign(symbol, field, default)` — field `"O","H","L","C","V"` (atau nama panjang/angka). Kalender diselaraskan ke base symbol: forward-fill, NaN sebelum bar pertama, tanpa look-ahead. Simbol hilang → NaN + peringatan di manifest.
- `SetForeign(symbol[, field, priceField])`, `SetForeign()` untuk restore ke base symbol. Simbol hilang → error runtime.
- `StaticVarGet(name)`, `StaticVarSet(name, value)`, `StaticVarSetText(name, text)`, `StaticVarGetText(name)`, `StaticVarRemove(name)`, `StaticVarAdd(name, value)`, `StaticVarGetAt(name, idx)`, `StaticVarSetAt(name, idx, value)`, `StaticVarInc(name, delta)` — state per-run, dibagi lintas simbol dalam urutan universe, direset tiap backtest/scan/explore.
- `AddToComposite(array, "~Nama", field, flags)` — tulis ke virtual symbol store per-run (`Foreign("~Nama","C")` membacanya); tidak menulis ke `data/`. Flag: `atcFlagEnableInBacktest/Explore/Scan`.
- `Filter` (boolean series untuk Scan/Explore), `AddColumn(array, "Nama", format)`, `AddTextColumn(text, "Nama", format)`, `SetSortColumns(...)`.
- `Plot(series, "nama", color, style)`, `PlotShapes(shapes, color, layer, condition)`.
- `Status("action")` dengan konstanta `actionBacktest`, `actionPortfolio`, `actionExplore`, `actionScan`, `actionIndicator`; `Status("actionex")` (minimal 0), `Status("barindex")`, `Status("lastbarinrange")`.

---

## 5. Optimizer eksternal (T5.6)

```text
OptimizerSetEngine("spso");       // spso | trib | cmae | <nama plugin> | "jsonl:<perintah>"
OptimizerSetOption("Runs", 5);
OptimizerSetOption("MaxEval", 200);
OptimizerSetOption("TimeoutMs", 5000);  // khusus jsonl
```
- Opsi tak dikenal → error saat optimasi (bukan saat parse).
- Engine bawaan deterministik dengan seed; kandidat kontinu dipetakan ke grid `Optimize()` (step), dibatasi `Runs`/`MaxEval` dan `max_combinations`.
- Plugin: shared library dengan simbol C `OptimizerInit/SetOption/Run/Finalize` (header `crates/ab-optimize/optimizer_plugin.h`), dicari di `data/optimizers/`, `AMIRUST_OPTIMIZER_PATH`, atau `$AMIRUST_DATA_DIR/optimizers`. Plugin = kode dipercaya, dimuat in-process.
- `jsonl:<perintah>`: protokol JSON-lines (`init` → `eval`/`score` → `done`).
- Tanpa direktif: grid/`smart` lama.

---

## 6. Custom Backtester Interface (G11)

Aktif hanya jika ada cabang `Status("action") == actionPortfolio` atau `actionBacktest`.

```text
if (Status("action") == actionPortfolio) {
    bo = GetBacktesterObject();
    bo.PreProcess();
    for (i = 0; i < BarCount; i++) {
        bo.HandleStops();
        bo.ProcessTradeSignals(i);
    }
    bo.PostProcess();
}
```

### Objek `Backtester`
- Properti read-only: `Cash`, `Equity`, `InitialEquity`, `PositionCount`, `LongCount`, `ShortCount`, `Bars`, `Symbol`, `Symbols`, `Stats` (dan subset `Settings`). Menulis properti → error runtime.
- Siklus hidup: `PreProcess()`, `HandleStops()`, `ProcessTradeSignals(bar)` (idempoten per bar), `PostProcess()`.
- Iterasi: `GetFirstTrade/GetNextTrade`, `GetFirstOpenPos/GetNextOpenPos`, `GetFirstSignal/GetNextSignal`.
- Low-level: `EnterTrade(symbol, price, shares, roundLot)`, `ExitTrade(symbol, price, shares)`, `ScaleTrade(symbol, price, shares)`, `CancelPendingOrders(symbol)`; untuk `actionBacktest` symbol boleh `""`. Semua lewat mesin eksekusi & cek kas.
- `Stats`: subset read-only dari `Metrics` (`NetProfit`, `CAR`, `MaxDrawdown`, `Sharpe`, `NumTrades`, ...).
- `AddCustomMetric(name, value, combineMethod)` dengan `combineSum`, `combineMax`, `combineMin`, `combineAvg`, `combineLast` → `BacktestResult.custom_metrics`, laporan HTML/PDF, `Optimize.csv`, dan objektif `objective: "custom:<nama>"`.

### Objek read-only
- `Trade`: `Symbol`, `EntryPrice`, `ExitPrice`, `EntryTime`, `ExitTime`, `Shares`, `PnL`, `Commission`, `BarsInTrade`, `IsLong`, `IsOpen`, `Reason`, `LegIndex`.
- `OpenPos`: `Symbol`, `Shares`, `Price`, `EntryPrice`, `PnL`, `IsLong`.
- `Signal`: `Symbol`, `Bar`, `IsBuy`, `IsSell`, `IsShort`, `IsCover`, `Price`, `Score`, `PositionSize`.

Script default (contoh di atas) menghasilkan hasil identik dengan engine default, single-symbol maupun portofolio. Melewati `ProcessTradeSignals` pada bar tertentu mencegah eksekusi bar tersebut.

---

## 7. Contoh lengkap

### SMA cross + stop + optimasi
```text
function TrendSignal() {
    fast = Optimize("fast", 10, 5, 25, 5);
    slow = Optimize("slow", 30, 20, 80, 10);
    return Cross(MA(C, fast), MA(C, slow));
}
Buy  = TrendSignal();
Sell = Cross(MA(C, slow), MA(C, fast));
ApplyStop(stopTypeLoss, stopModePercent, 8);
SetTradeDelays(1, 1, 1, 1);
BuyPrice = Open;
PositionSize = -100;
```

### Order limit
```text
Buy = Cross(MA(C, 10), MA(C, 30));
Sell = Cross(MA(C, 30), MA(C, 10));
BuyOrderType = 1;              // Limit
BuyLimitPrice = Close * 0.99;
SellOrderType = 1;
SellLimitPrice = Close * 1.01;
```
Buy limit hanya terisi bila `low` menyentuh harga limit; gap di bawah limit diisi di `open`.

### Trailing stop ATR
```text
Buy = Cross(MA(C, 20), MA(C, 50));
Sell = Cross(MA(C, 50), MA(C, 20));
ApplyStop(stopTypeTrailing, stopModePoint, 2 * ATR(14), 1, true, 2);
PositionSize = -100;
```

### Multi-simbol (ranking lintas simbol)
```text
score = ROC(C, 20);
PositionScore = score;
Buy = score > 0 && C > MA(C, 50);
Sell = C < MA(C, 50);
ScaleIn = score > 5 && Cross(MA(C, 10), MA(C, 20));
ScaleOut = score < 0;
PositionSize = -25;
```

### Scaling multi-leg (portofolio)
```text
Buy = Cross(MA(C, 10), MA(C, 30));
Sell = Cross(MA(C, 30), MA(C, 10));
ScaleIn = C > MA(C, 20) && Cross(MA(C, 5), MA(C, 10));
ScaleOut = C < MA(C, 30);
PositionSize = -50;
```

### Scan/Explore
```text
Filter = Cross(MA(C, 5), MA(C, 20));
AddColumn(C, "Close", 1.2);
AddTextColumn("siap", "Status", 1.0);
SetSortColumns(-3);
```

---

## 8. Batasan

- Model waktu harian; tidak ada intraday.
- Bukan AFL penuh: `SetOption` di luar whitelist ditolak; beberapa fungsi/objek AmiBroker tidak tersedia.
- `Status("actionex")` minimal 0; subset properti `Settings`/`Stats` terbatas.
- Plugin optimizer dimuat in-process; panic/segfault plugin dapat memengaruhi host (hanya muat plugin tepercaya).
- Hasil data Yahoo adjusted ≠ AmiBroker.
