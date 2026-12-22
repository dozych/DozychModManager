# Каталог Dozych

Каждый архив лежит в этой папке под именем `<id>.zip`. В корне ZIP нужен manifest.json по [схеме](../DozychModManager/docs/manifest-schema.json). В архиве также должны быть один GPK по пути из files и при желании preview.png. target_package — точный CompositeName из индекса.

Добавьте в массив catalog.json объект с полями id, name, version, target_package и sha256. Первые четыре значения должны совпадать с manifest.json. Здесь sha256 относится ко всему ZIP, внутри манифеста — к GPK. Пример получения хеша в PowerShell:

    (Get-FileHash .\example.zip -Algorithm SHA256).Hash.ToLowerInvariant()

ID уникален без учёта регистра, до 100 латинских букв, цифр, подчёркиваний или дефисов. Каталог до 1 МиБ, архив до 95 МиБ. Публикуйте только разрешённые к распространению моды. Программа читает ветку main через raw.githubusercontent.com. Изменения могут появиться с задержкой из-за кеша GitHub.

Для карточки мода можно указать author, description, size (размер ZIP в байтах) и screenshots (0–6). Снимки каталога разместите рядом с архивом под именами <id>-1.png, <id>-2.png и далее. Локальный ZIP может содержать preview.png и screenshot1.png … screenshot5.png. Каждый PNG до 8 МиБ, до 4096 пикселей по каждой стороне.
