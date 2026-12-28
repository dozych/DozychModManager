# Подпись DozychModManager.exe

Для публичной подписи нужен проверенный профиль Microsoft Artifact Signing Public Trust. Настройте федерацию GitHub OIDC в Entra для repo:dozych/DozychModManager:ref:refs/heads/main. Назначьте приложению роль Artifact Signing Certificate Profile Signer на выбранном профиле.

В Settings → Secrets and variables → Actions задайте секреты AZURE_CLIENT_ID, AZURE_TENANT_ID, AZURE_SUBSCRIPTION_ID и переменные SIGNING_ACCOUNT, SIGNING_PROFILE. Последней задайте SIGNING_ENDPOINT с адресом региона профиля. Закрытый ключ остаётся у сервиса.

Пустой SIGNING_ENDPOINT сохраняет прежнюю публикацию без подписи. При включённой подписи ошибка проверки или отсутствие метки времени блокирует релиз. Подписывается EXE из Releases при публикации новой версии в main. Тестовые артефакты Build остаются без подписи.

[Настройка OIDC](https://github.com/Azure/artifact-signing-action/blob/main/docs/OIDC.md)
