; Дополнения к стандартному установщику Tauri. Их вызывает окно установщика (папка installer в корне проекта).

!define MUI_UNCONFIRMPAGE_TEXT_TOP "Лаунчер и все скачанные версии будут удалены."

; Галочка про миры включена заранее (функция — в Russian.nsh).
!define MUI_CUSTOMFUNCTION_UNGUIINIT un.CheckWorlds

!macro NSIS_HOOK_POSTINSTALL
  ; В тихом режиме Tauri всегда ставит ярлык на рабочий стол. С ключом /NODESKTOP остаётся только меню «Пуск».
  ; Вместе с ним передаётся /NS: он отключает оба ярлыка, а нужный создаём здесь.
  ${GetOptions} $InstallerArgs "/NODESKTOP" $R0
  ${IfNot} ${Errors}
    StrCpy $NoShortcutMode 0
    Call CreateOrUpdateStartMenuShortcut
    !insertmacro IsShortcutTarget "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    Pop $ShortcutTargetMatches
    ${If} $ShortcutTargetMatches = 1
      Delete "$DESKTOP\${PRODUCTNAME}.lnk"
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
    !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
    ; Файлы игры убирает сам лаунчер (src/uninstall.rs): он знает выбранную папку и умеет класть миры в корзину.
    ${If} $DeleteAppDataCheckboxState = 1
      ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --remove-files --with-worlds' $R0
    ${Else}
      ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --remove-files' $R0
    ${EndIf}
    ${If} $R0 <> 0
      MessageBox MB_OK|MB_ICONEXCLAMATION "Часть файлов удалить не удалось: они заняты или не поместились в корзину.$\nОни остались в папке:$\n$INSTDIR" /SD IDOK
    ${EndIf}
  ${EndIf}
  ; Дальше установщик Tauri стёр бы папки мимо корзины. Всё нужное уже сделано.
  StrCpy $DeleteAppDataCheckboxState 0
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegKey HKCU "${MANUPRODUCTKEY}"
    DeleteRegKey /ifempty HKCU "${MANUKEY}"
  ${EndIf}
!macroend
