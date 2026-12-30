<div align="center">

<img src=".github/readme/banner-ru.jpg" width="100%" alt="Battery Hub: Заряд всех ваших беспроводных мышей, клавиатур, гарнитур и геймпадов в одном месте в Windows." />

<p>
  <a href="README.md"><img src=".github/readme/lang-en.svg" height="34" alt="English" /></a>
  <a href="README.es.md"><img src=".github/readme/lang-es.svg" height="34" alt="Español" /></a>
  <a href="README.zh.md"><img src=".github/readme/lang-zh.svg" height="34" alt="简体中文" /></a>
  <a href="README.he.md"><img src=".github/readme/lang-he.svg" height="34" alt="עברית" /></a>
  <a href="README.pt.md"><img src=".github/readme/lang-pt.svg" height="34" alt="Português" /></a>
  <a href="README.ru.md"><img src=".github/readme/lang-ru-active.svg" height="34" alt="Русский" /></a>
</p>

<p>
  <a href="https://github.com/battery-hub/battery-hub/releases/latest"><img src=".github/readme/download-ru.svg" height="44" alt="Скачать для Windows" /></a>
  <a href="https://apps.microsoft.com/detail/9NNT29WSSV7S?cid=readme"><img src=".github/readme/store.svg" height="44" alt="Microsoft Store" /></a>
  <a href="https://battery-hub.github.io/battery-hub/coffee.html?from=readme"><img src=".github/readme/coffee-ru.svg" height="44" alt="Угостить кофе" /></a>
</p>

<p>
  <a href="https://github.com/battery-hub/battery-hub/releases/latest"><img src="https://img.shields.io/github/v/release/battery-hub/battery-hub?sort=semver" alt="Последний релиз" /></a>
  <a href="https://github.com/battery-hub/battery-hub/releases"><img src="https://img.shields.io/github/downloads/battery-hub/battery-hub/total" alt="Загрузки" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/battery-hub/battery-hub" alt="Лицензия" /></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%2F%2011-0078D6" alt="Платформа: Windows 10/11" />
</p>

</div>

Battery Hub считывает уровень заряда беспроводных устройств напрямую через их приёмники, кабели и Bluetooth, показывает его на единой панели и в области уведомлений и предупреждает, пока что-нибудь не разрядилось. Приложение бесплатное, с открытым исходным кодом и работает полностью на вашем компьютере.

<p align="center">
  <a href="#возможности">Возможности</a> •
  <a href="#установка">Установка</a> •
  <a href="#начало-работы">Начало работы</a> •
  <a href="#поддерживаемые-устройства">Поддерживаемые устройства</a> •
  <a href="#устранение-неполадок">Устранение неполадок</a> •
  <a href="#конфиденциальность">Конфиденциальность</a>
</p>

<img src=".github/readme/tour-ru.png" width="100%" alt="Панель в трее со всеми устройствами и их зарядом и история за неделю: оставшееся время, скорость разряда и последняя зарядка" />

## Возможности

- **Все устройства в одном месте**: мыши, клавиатуры, гарнитуры и геймпады, у каждого цветной индикатор заряда.
- **Значки в области уведомлений**: живой индикатор заряда для каждого устройства рядом с часами.
- **История и прогнозы**: графики за 24 часа и 7 дней, скорость разряда, оставшееся время и время последней зарядки.
- **Уведомления о низком заряде**: уведомление Windows на выбранном вами уровне, для всех устройств сразу или для каждого отдельно.
- **Понимает, когда устройство выключено**: показывает *Спит или выключено* вместо устаревших данных.
- **Настройка неизвестных устройств**: 30-секундное сканирование находит уровень заряда устройств, которые не распознаются автоматически.
- **Семь языков**: English, Español, 简体中文, 繁體中文, עברית, Português и Русский.
- **Создано для Windows 11**: светлая и тёмная темы, всплывающее окно в трее, уменьшение анимации и автоматические обновления.

## Установка

**Microsoft Store**

Установите из [Microsoft Store](https://apps.microsoft.com/detail/9NNT29WSSV7S?cid=readme). Магазин устанавливает приложение без предупреждения SmartScreen и сам его обновляет.

**Установщик**

Скачайте `Battery-Hub-Installer-x.y.z.exe` из [последнего релиза](https://github.com/battery-hub/battery-hub/releases/latest) и запустите его. Battery Hub устанавливается для текущего пользователя и не требует прав администратора.

**Диспетчер пакетов Windows**

```powershell
winget install DORON177.BatteryHub
```

> [!NOTE]
> Установщик не подписан цифровой подписью, поэтому Windows SmartScreen может показать **«Система Windows защитила ваш компьютер»**. Выберите **Подробнее → Выполнить в любом случае**. Сертификаты подписи стоят ежегодной платы, которую этот бесплатный проект не может себе позволить.

> [!WARNING]
> Battery Hub публикуется только на [github.com/battery-hub/battery-hub](https://github.com/battery-hub/battery-hub), [battery-hub.github.io/battery-hub](https://battery-hub.github.io/battery-hub/), в [Microsoft Store](https://apps.microsoft.com/detail/9NNT29WSSV7S?cid=readme) и в winget (`DORON177.BatteryHub`). Другие сайты с этим названием, например battery-hub.net, не относятся к этому проекту. Не скачивайте с них.

<details>
<summary><strong>Проверка загруженного файла</strong></summary>
<br>

Каждый релиз содержит `SHA256SUMS.txt`. Релизы 2.x собираются и публикуются через [GitHub Actions](.github/workflows/release.yml) из коммита с тегом; версия 3.0.0 собрана на компьютере разработчика из кода с тегом `v3.0.0` и загружена оттуда. В папке, куда вы скачали установщик, выполните:

```powershell
Get-FileHash .\Battery-Hub-Installer-*.exe -Algorithm SHA256
```

и сравните результат с хешем в `SHA256SUMS.txt` этого релиза. Тот же хеш можно найти на [VirusTotal](https://www.virustotal.com/gui/home/search), чтобы посмотреть результаты проверки именно этого файла.

</details>

## Начало работы

### Добавление устройства

Откройте **Добавить устройство**. Устройства, которые Battery Hub распознаёт, отмечены как **Поддерживается**: просто нажмите **Добавить**. Для любого другого устройства нажмите **Настроить**:

1. Запустите 30-секундное сканирование.
2. Выключите и включите устройство во время сканирования. Многие беспроводные устройства сообщают заряд только при включении.
3. Выберите значение, которое совпадает с текущим уровнем заряда.
4. Если устройство использует другую шкалу, введите реальный уровень, и дальше Battery Hub будет пересчитывать его сам.

### Панель

Каждая карточка показывает уровень заряда с зелёным, жёлтым или красным кольцом, идёт ли зарядка, оставшееся время и давность показаний. Нажмите на карточку, чтобы увидеть полную историю. В меню ⋯ можно переименовать устройство, сменить его значок или скрыть его, а карточки можно перетаскивать, чтобы изменить порядок. Скрытые устройства сохраняют настройку, больше не опрашиваются и могут быть восстановлены в любой момент.

### Настройки

Язык, тема, плотность карточек, уменьшение анимации, уровень низкого заряда, значки в трее, запуск при входе в систему и интервал обновления.

## Поддерживаемые устройства

Battery Hub напрямую считывает сотни устройств Logitech, Razer, SteelSeries, HyperX, Corsair, ASUS, Sony, MCHOSE, VXE, ATK, VGN, Redragon и многих других брендов, а также геймпады Xbox, PlayStation, Nintendo, 8BitDo и Flydigi и любые Bluetooth-устройства, которые сообщают заряд Windows. Большинство остальных устройств можно добавить через **Настроить**.

Смотрите [полный список устройств](README.md#supported-devices) (на английском) или список [на сайте](https://battery-hub.github.io/battery-hub/). Если устройство работает неправильно, [сообщите нам](https://github.com/battery-hub/battery-hub/issues/new?template=device-support.yml).

## Устранение неполадок

- **Что-то не работает.** Откройте **Настройки → Помощь** и нажмите **Запустить проверку**. Она проверит установку, компьютер и устройства, покажет, в чём проблема, и может открыть заполненный запрос в поддержку.
- **Значка нет на панели задач.** Windows прячет новые значки за стрелкой **^**. Перетащите значок Battery Hub оттуда на панель задач или включите его в Windows: **Параметры → Персонализация → Панель задач → Другие значки в области уведомлений**.
- **Устройство не распознаётся.** После двух сканирований без результата или трёх неудачных чтений подряд появляется кнопка **Отправить отчёт об устройстве**. Она открывает на GitHub заполненный запрос, который вы можете проверить и отправить.
- **Сканирование ничего не находит.** Запустите его снова и выключите и включите устройство во время сканирования.
- **«Не удаётся прочитать заряд этого устройства».** Некоторые устройства блокируют запросы заряда на уровне драйвера, и прочитать их нельзя.
- **MCHOSE V9 Turbo+ показывает «needs Python + hid module».** Через Python эту гарнитуру читает только версия 2. Обновитесь до версии 3: ей Python не нужен.
- **Журналы** сохраняются в `%APPDATA%\battery-hub-rust\battery-hub.log`.

## Конфиденциальность

Battery Hub работает полностью на вашем компьютере и ничего не собирает. В интернет он выходит только к GitHub: чтобы проверить и скачать обновления и для проверки версии в **Настройки → Помощь**. Отчёты об устройствах и запросы в поддержку открывают в браузере заполненную форму GitHub, и ничего не отправляется, пока вы сами её не отправите. История заряда и настройки хранятся в `%APPDATA%\battery-hub-rust`.

## Участие в разработке

Запросы на поддержку устройств, переводы и pull request-ы приветствуются. Смотрите [CONTRIBUTING.md](CONTRIBUTING.md), чтобы начать, [CHANGELOG.md](CHANGELOG.md) с историей релизов и [SECURITY.md](SECURITY.md), чтобы сообщить о проблеме безопасности.

## Благодарности

Протоколы устройств основаны на работе этих проектов с открытым исходным кодом, и каждый драйвер указывает свои источники: [HeadsetControl](https://github.com/Sapd/HeadsetControl), [OpenRazer](https://github.com/openrazer/openrazer), [rivalcfg](https://github.com/flozz/rivalcfg), [openinzone](https://github.com/penguinwokrs/openinzone), [SDL](https://github.com/libsdl-org/SDL), [OpenLinkHub](https://github.com/jurkovic-nikola/OpenLinkHub), [HaloBattery](https://github.com/HeyOkay/HaloBattery), HID-драйверы ядра Linux.

## Поддержать проект

Battery Hub бесплатен и останется бесплатным. Если он спас вас от разряженной мыши посреди игры, можно [угостить его кофе](https://battery-hub.github.io/battery-hub/coffee.html?from=readme). Это помогает развивать проект и добавлять поддержку новых устройств.

## Лицензия

[MIT](LICENSE) © 2026 Battery Hub contributors
