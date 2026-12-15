# Как выпустить релиз Cognac

Релиз публикуется только после того, как вы сами посмотрели состав архивов и результаты тестов. Ни один инструмент здесь ничего не публикует: Actions создаёт **черновик**, а опубликовать его можно только вручную на GitHub.

## 0. Один раз: ключ подписи

```powershell
python -I tools\release_sign.py keygen
```

- Закрытый ключ сохраняется в `%USERPROFILE%\.cognac\update-signing-key.txt`. Папку внутри репозитория команда отклоняет, существующий ключ не перезаписывает. Сделайте офлайн-копию: потерянный ключ не позволит подписать обновление для уже выпущенных лаунчеров.
- Ключ, созданный до переименования проекта, лежит в `%USERPROFILE%\.victoriaengine\`. Инструменты ищут новую папку, поэтому укажите путь сами: `--key <файл>` есть у `make_release.py` и `release_sign.py`.
- Команда печатает строку `{"id": "...", "public": "..."}`. Её нужно добавить в `"keys"` файла `launcher/cognac/backend/update_keys.json` **до** сборки лаунчера. Лаунчер без ключа не примет ни одного обновления.
- Для GitHub Actions: Settings → Secrets and variables → Actions → `COGNAC_UPDATE_SIGNING_KEY` = содержимое файла ключа (64 hex-символа).

Смена ключа: добавить новый открытый ключ рядом со старым, выпустить релиз, подписанный старым ключом, и только в следующем релизе подписывать новым.

## 1. Версии

| Где | Что |
|---|---|
| `launcher/cognac/backend/common.py` | `VERSION = "X.Y.Z"` |
| `runtime-src/apps/larp/src/main.rs`, `apps/larp/cognac.rc` | версия рантайма `A.B.C.D` |
| `runtime-src/build-city.ps1` | `LARP_BUILD`, `LARP_COMMIT` |
| `runtime-src/package-city.py` | `RUNTIME_VERSION` |
| `CHANGELOG.md` | запись релиза |

## 2. Тесты

```powershell
python -m unittest discover -s tests -p "test_cognac*.py"
```

```powershell
cd runtime-src; cargo test --release -p larp-gpu --lib
```

## 3. Сборка

```powershell
cd runtime-src; .\build-city.ps1
```

```powershell
python -I tools\build_release.py --out dist\X.Y.Z --webview2-nupkg <Microsoft.Web.WebView2 .nupkg>
```

Окно лаунчера `CognacLauncher.exe` собирается здесь же из `launcher\native\host` (нужны MSVC и пакет WebView2 SDK от Microsoft; версия и SHA-256 пакета закреплены в `build.ps1`). Вместо пакета можно дать готовый файл: `--host <CognacLauncher.exe>`. Сборка повторяемая: одни и те же исходники дают один и тот же SHA-256.

Моста для лаунчера 1.3.0 (`--bridge`, архив `VictoriaEngine-X.Y.Z-win64-portable.zip`) в релизах CognacEngine нет: 1.3.0 принимает его только из релиза репозитория, который действительно называется `tsyeyeywy-jpg/VictoriaEngine`, а GitHub после переименования отдаёт адреса с `CognacEngine`. Пользователи 1.3.0 переходят один раз и вручную, порядок в README.

```powershell
python -I runtime-src\package-city.py dist\X.Y.Z\Cognac-X.Y.Z-win64-portable.zip <SDL3 zip или прошлый runtime zip> --launcher-sha256 <хэш из build_release>
```

`package-city.py` требует полный набор шейдеров (158 плоских файлов и 176 `.dxil`), берёт SDL3 только с закреплённым SHA-256 и отклоняет любой файл с локальным путём профиля (`C:\Users\...`). Файл `cognac-runtime.json` остаётся ровно `{"format":1,"runtime":"Cognac"}`: лаунчер 1.3.0 проверяет его побайтно. Версия рантайма хранится в `BUILD.txt`.

## 4. Манифест, суммы, подпись

```powershell
python -I tools\make_release.py --tag vX.Y.Z --launcher dist\X.Y.Z\Cognac-X.Y.Z-win64-portable.zip --runtime dist\X.Y.Z\Cognac-runtime-A.B.C.D-win64.zip --bundle dist\X.Y.Z\Cognac-X.Y.Z-with-runtime-A.B.C.D-win64.zip --changes-ru notes-ru.txt --changes-en notes-en.txt --sign
```

Перед записью `make_release.py`:

- открывает каждый архив и сверяет имена и версии;
- проверяет архив рантайма теми же правилами, что и лаунчер;
- отклоняет пользовательские файлы (`user.env`, `user.ps1`, `game-dir.txt`), ключи, `game_scarlett_master.exe`, дампы и папки `data`, `cache`, `logs`, `saves`;
- отклоняет текст с локальным путём профиля;
- проверяет манифест правилами лаунчера;
- подписывает манифест и проверяет, что ключ есть в `update_keys.json`.

Затем:

```powershell
python -I tools\release_sign.py verify dist\X.Y.Z\update-manifest.json
```

## 5. Что показать перед публикацией

- список ассетов: `Cognac-X.Y.Z-win64-portable.zip`, `Cognac-runtime-A.B.C.D-win64.zip`, `Cognac-X.Y.Z-with-runtime-A.B.C.D-win64.zip`, `update-manifest.json`, `update-manifest.sig`, `SHA256SUMS.txt`, `CHANGELOG.md`;
- состав каждого архива (по папкам верхнего уровня) и их SHA-256;
- результаты тестов (TEST-RESULTS.md);
- проверка вручную: в архивах нет игровых файлов, сохранений, личных данных, дампов памяти и закрытых SDK. DLSS и Agility ставятся отдельно через «Компоненты» и в архив не входят.

## 6. Черновик и публикация

- Вручную: GitHub → Releases → Draft new release, тег `vX.Y.Z`. Загрузите ассеты из п. 5 и опубликуйте после проверки.
- Через Actions: загрузите архив рантайма (и бандл) в черновик с тегом `vX.Y.Z`. Затем Actions → «Release draft» → Run workflow (`tag`, `runtime`, `channel`). Workflow проверяет входные данные, гоняет тесты, собирает лаунчер, делает манифест, подписывает его ключом из секрета и загружает всё в черновик. Опубликованный релиз он не трогает.

Стабильный релиз должен быть не пре-релизом и иметь тег ровно `vX.Y.Z`. Экспериментальный релиз публикуется как pre-release с тегом вида `vX.Y.Z-rc.N` и доступен только в канале «Экспериментальные».

## 7. После публикации

- Проверьте на чистой копии лаунчера: «Проверить обновления» должен найти релиз и показать подпись как верную.
- Если опубликован ошибочный релиз, не удаляйте его. Выпустите следующий с исправлением: лаунчеры, которые уже обновились, получат его штатно, а у кого установка не удалась, остались на старой версии благодаря автоотказу.
