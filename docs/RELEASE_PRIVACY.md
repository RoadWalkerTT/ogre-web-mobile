# 發佈驗證與私隱防護

**繁體中文** · [English](en/RELEASE_PRIVACY.md) · [文件索引](README.md)

## 提交及一般 CI

- 使用經本人核實的 GitHub noreply 提交電郵及可公開名稱。部署憑證應透過 CI secrets 或環境變數，不得寫入 Git、文件、範例或成品。
- 以 repository 相對連結代替本機絕對路徑。一般 CI 檢查當前源碼；可啟用 `STRICT_GIT_PRIVACY` 驗證新的提交身份。
- 在本機執行 `python3 scripts/privacy-scan.py --source HEAD` 檢查當前提交；`--history` 檢查本地已抓取的所有可達 refs。它只檢查已知格式，並非私人資料不存在的保證。尚未提交的檔案可另按路徑傳入掃描器。報告以分類及數量顯示，不輸出原值。

## iOS SwiftPM candidate

1. 使用獨立 macOS workflow，在受控的 release branch 或手動觸發，進行 Metal regression test 及 CI 封裝，取得已通過私隱掃描的 candidate ZIP 及 checksum。
2. 版本標籤和 `Package.swift` 的下載 URL、SHA-256 必須對應同一個已測試成品。不要用未驗證的本機 binary，或直接覆蓋現有 checksum-pinned release。
3. 正式 tag workflow 必須通過原始碼、歷史、各平台測試、成品掃描及統一 manifest gate。若應保留的 candidate ZIP 與新 CI 成品的內部內容不符，或 checksum 不符，停止發佈及重新核實；不能為追求 CI 綠燈而跳過。
4. 不同 package registry 的發佈並非真正單一原子交易。所有發佈均以同一前置 gate 為條件，消費前重新驗證 manifest。若仍有渠道寫入失敗，應保留已驗證成品並處理個別重試，不覆寫現有版本。

## 歷史或 Release 私隱事故

先撤銷已確認外露的 credential（若有），並隔離受影響資料。先做只讀全面核查及隔離 history rewrite rehearsal；清理公開 branch/tag、撤下已發佈檔案或聯絡外部支援，須另外核准。GitHub 快取、唯讀 PR refs、fork 及第三方 clone 不能靠新增 commit 清除。即使本機檢查通過，也要獨立重查公開 refs 與所有成品。

詳見 [GitHub 敏感資料清理指引](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/removing-sensitive-data-from-a-repository)。
