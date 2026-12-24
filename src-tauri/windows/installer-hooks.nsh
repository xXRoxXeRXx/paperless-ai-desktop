; The "Send to" entry of the file manager (#59): a shortcut in the user's SendTo folder that starts the
; app with `--send` and the selected files (SEND_ARGUMENT in src/sent_files.rs).
;
; Every update runs the installer again. The value "SendTo" remembers that the entry was added, so
; one the user deleted does not come back.

!macro NSIS_HOOK_POSTINSTALL
  Push $0
  ReadRegStr $0 HKCU "${MANUPRODUCTKEY}" "SendTo"
  ${If} $0 == ""
  ${OrIf} ${FileExists} "$SENDTO\${PRODUCTNAME}.lnk"
    CreateShortcut "$SENDTO\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe" "--send"
    WriteRegStr HKCU "${MANUPRODUCTKEY}" "SendTo" "1"
  ${EndIf}
  Pop $0
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    Delete "$SENDTO\${PRODUCTNAME}.lnk"
    DeleteRegValue HKCU "${MANUPRODUCTKEY}" "SendTo"
    DeleteRegKey /ifempty HKCU "${MANUPRODUCTKEY}"
  ${EndIf}
!macroend
