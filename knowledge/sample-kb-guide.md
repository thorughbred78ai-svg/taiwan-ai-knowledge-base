# 知識庫使用說明（範例）

把文件放入指定資料夾（環境變數 KB_ROOT），按「重新索引資料夾」即可建立索引。
支援 md、txt、json、csv、html。網址來源僅限白名單（KB_URL_ALLOWLIST，
預設 gov.tw），且只接受 https。提問時系統先檢索相關段落，
再由本機模型 qwen3.5:0.8b（think:false）依來源回答並附引用。
查無來源時回 cannot_judge，不捏造答案。機密與個資不得放入知識庫或提問。
