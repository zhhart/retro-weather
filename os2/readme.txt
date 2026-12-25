Retro Weather for ArcaOS and OS/2
=================================

This is a first test version.

  weatherpm.exe   the weather in a window
  weather.exe     the weather in a text window (try: weather --help)

Needs: ArcaOS 5, or OS/2 Warp 4 with the 32-bit TCP/IP stack (version 4.1 or
later), a Pentium Pro or later processor, and an internet connection. Nothing
else has to be installed.


Starting
--------

1. Unzip the folder to a drive you can write to. The settings are kept next to
   the programs, in weather.ini.
2. Check that the date and time of the computer are right. Secure connections
   fail when the clock is far off.
3. Open weatherpm.exe, type a city or postal code, and press Enter. Press Enter
   again for the marked place, or click another one.

Keys: Ctrl+F find a place, F5 refresh, F3 exit, Ctrl+1 to Ctrl+6 pages, arrow
keys to change pages and scroll. The theme, units, clock, automatic refresh and
starting place are on the Settings page.


If something does not work
--------------------------

Open a text window in this folder and run:

  weather Denver > log.txt 2>&1

If that works but weatherpm.exe does not, the problem is in the window part. If
it does not, the message says what went wrong. Please send log.txt, a picture of
the screen if there is something to see, and the last entries of
\POPUPLOG.OS2 if the program was closed by the system.

  HTTPS_PROXY=http://host:port   uses a proxy
  WEATHER_CA_FILE=file.pem       adds root certificates


Credits
-------

Forecasts, air quality and place search: Open-Meteo.com (CC BY 4.0). Weather
alerts: US National Weather Service.

The programs contain Mbed TLS (Apache License 2.0), letters from the Liberation
and DejaVu fonts, and root certificates from the Mozilla list. The licenses are
in the licenses folder. Retro Weather itself has the MIT license.
