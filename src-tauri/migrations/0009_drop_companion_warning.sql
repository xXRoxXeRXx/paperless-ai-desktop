-- US-016: the Companion Mode warning before adding a Watched Folder is gone; forget its setting.
DELETE FROM app_settings WHERE key = 'ui.companion_warning_dismissed';
