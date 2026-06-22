# Third-party binaries

## AsusWinIO64.dll

- **Copyright:** © ASUSTek COMPUTER INC.
- **Origin:** Part of the ASUS System Analysis driver package, installed with the
  [MyASUS](https://apps.microsoft.com/store/detail/myasus/9N7R5S6B0ZZH) app /
  [ASUS System Control Interface](https://www.asus.com/support/faq/1047338/). On a
  machine with MyASUS installed, the same file can be found under:

  ```
  C:\Windows\System32\DriverStore\FileRepository\asussci2.inf_amd64_*\ASUSSystemAnalysis\AsusWinIO64.dll
  ```

- **Why it's here:** `asus-fan-broker` loads this DLL to talk to the ASUS embedded
  controller (fan RPM/PWM, CPU temperature). It is **not** built from this repo and
  is redistributed here only for convenience.

- **Runtime requirement:** The ASUS System Analysis service / driver must be present
  and running for this DLL to function - it brokers access to that driver, it does
  not install one.

This binary is **not** covered by this project's license. All rights belong to their
respective owner (ASUSTek COMPUTER INC.).
