# InstanceHarbor 1.4.0

系統需求與 [1.0.0](windows-1.0.0.md) 相同。和 1.3.0 一樣提供 Windows x64 與 Windows ARM64 的 Setup 與便攜版 ZIP，檔名分別帶 `windows-x64` 與 `windows-arm64`。ZIP 請完整解壓後執行 InstanceHarbor.exe。Setup 尚未簽章。

這一版新增全域記憶體與 JVM 參數、Setup 的語言選擇與完成頁，並讓 PowerShell 使用和 GUI 相同的建立流程。

## 新增

- **全域記憶體與 JVM 參數**（[#150](https://github.com/Command1264/InstanceHarbor/issues/150)）：「應用程式設定 → Java 與 JVM」新增「記憶體與 JVM 參數」，可設定最小記憶體、最大記憶體、垃圾回收器與 JVM 旗標。
  - 伺服器啟動時，每個欄位先用實例設定有填的值，實例留空時用全域值，全域也留空時用內建預設（最小 256 MiB、最大 1024 MiB、由 Java 選擇垃圾回收器、沒有額外旗標）。
  - JVM 旗標是一整組：實例有填任何一行，就整組取代全域旗標，不合併。
  - 實例設定的「Java 與 JVM」在每個欄位下方顯示實際值與來源（「使用實例設定」「沿用全域」「內建預設」），並列出「下次啟動使用」的完整參數。原本的「恢復預設值」改為「沿用全域」。
  - 全域值變更後，各伺服器在下次啟動時套用。
- **Setup 語言選擇**（[#149](https://github.com/Command1264/InstanceHarbor/issues/149)）：每次執行 Setup 都先詢問 English 或繁體中文，預設值依 Windows 顯示語言。選擇的語言套用到所有頁面與訊息。`/S` 靜默安裝不詢問，依預設值。
- **Setup 完成頁**（[#148](https://github.com/Command1264/InstanceHarbor/issues/148)）：新安裝、更新、修復與降級完成後顯示完成頁，「啟動 InstanceHarbor」預設勾選。InstanceHarbor 以一般權限啟動，不繼承 Setup 的系統管理員權限。`/S` 不顯示完成頁，也不啟動。
- **建立伺服器時下載 Purpur**（[#144](https://github.com/Command1264/InstanceHarbor/issues/144)）：「建立實例」的「核心來源」新增「Purpur 官方下載」，提供最新的成功建置，並以官方 MD5 核對下載的檔案。同一 build 再次建立時重用已下載的檔案。
- **從 PowerShell 建立伺服器**（[#144](https://github.com/Command1264/InstanceHarbor/issues/144)）：新增 `ihctl <工作區> create-preview <草稿 JSON>` 與 `create-confirm <請求 ID> <確認 JSON>`，使用和 GUI「建立實例」相同的預覽、檢查與建立工作。同一個建立工作在 GUI 與 PowerShell 都能重送與續做。用法見[開發指南](development.md)的「從 PowerShell 建立伺服器」。

## 移除

- **`ihctl` 的 `prepare` 與依位置傳值的 `create`**（[#144](https://github.com/Command1264/InstanceHarbor/issues/144)）：呼叫時回報 `CommandRemoved`。測試準備（權限插件、測試插件、世界類型、設定組、重建）改用 `create-preview`／`create-confirm` 草稿的選填欄位。
  - 由 `prepare` 建立的伺服器與它的 `prepare.json` 照常讀取，也可以用草稿的 `replace` 重建。
  - 升級前由 `prepare` 開始、尚未完成的重建或設定組建立，以 `ihctl <工作區> create-recover <原請求 ID>` 續做。
  - Human 伺服器不再需要先登記名稱與連接埠，走一般建立流程。

## 設定頁調整

- 「應用程式設定」的側欄加上分組（[#151](https://github.com/Command1264/InstanceHarbor/issues/151)），共 8 個分頁：
  - 一般：語言與外觀
  - 伺服器預設：Java 與 JVM、初始化預設、測試管理員
  - 伺服器資料夾與核心：伺服器資料夾、伺服器核心
  - 維護：清除快取
  - 關於：關於與更新
- 「管理資料夾」與「建立實例」合併為「伺服器資料夾」：上半部是管理資料夾，下半部是新伺服器的預設位置，兩塊共用頁尾的「還原變更」與「儲存設定」。
- 「全域 Java」改名為「Java 與 JVM」。

## 修正與改善

- **共用核心台數**（[#156](https://github.com/Command1264/InstanceHarbor/issues/156)）：實例詳細面板的「共用核心：N 台使用同一份」只計算伺服器清單中的伺服器。重建封存或伺服器清單以外的資料夾裡的同一份核心另外說明，不計入台數。
  - 「清除快取」把沒有伺服器使用、但仍被其他資料夾使用的共用核心列為「保留」，不刪除，也不計入可清除的大小。
- **下載進度百分比**（[#157](https://github.com/Command1264/InstanceHarbor/issues/157)）：建立 Purpur 伺服器與更新 Purpur 核心時，進度條顯示百分比與「已下載 / 總大小」。其他沒有官方大小的核心下載也一樣。檔案核對方式不變。
- 「最近操作」欄的建立工作顯示「建立」。

## 從 1.3.0 升級

1. 正常停止所有伺服器。
2. 執行 1.4.0 Setup（x64 電腦用 `windows-x64`，ARM64 電腦用 `windows-arm64`），或在「關於與更新」用應用程式內更新。更新會沿用原本的安裝範圍與資料夾。
3. Setup 會關閉 1.3.0 的 GUI 與 Manager；有伺服器執行時 Setup 會等待，不替妳停止伺服器。

既有工作區不需要轉換。沒有設定全域記憶體與 JVM 參數時，伺服器的啟動參數與 1.3.0 相同。

## 回退到 1.3.0

- 全域記憶體與 JVM 參數存在工作區新的 `global-jvm.json`。1.3.0 不讀這個檔案：回退後，實例留空的欄位改用內建預設（最小 256 MiB、最大 1024 MiB），不再沿用全域值。重新使用 1.4.0 時讀回原設定。
- 1.3.0 可以照常讀取 1.4.0 建立的伺服器登記與 `prepare.json`。
- 以 `replace` 重建進行到一半時回退，1.3.0 無法續做；請先用 1.4.0 完成或放棄重建。
- 回退前請備份工作區，並正常停止伺服器、結束 GUI 與 Manager。

## 已知限制

- 實例留空的欄位一律沿用全域值，無法明確指定「由 Java 選擇」或「不加旗標」來蓋過全域值。需要時請修改全域值，或在實例填入明確的值。
- ARM64 版本尚未在 ARM64 實機上執行伺服器（[#66](https://github.com/Command1264/InstanceHarbor/issues/66)）。

此公開版本使用合成路由資料。預設不替任何身分授予權限；請由使用者自行管理伺服器權限。
