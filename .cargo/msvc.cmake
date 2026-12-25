# Das Crate `cmake` ersetzt mit dem Visual-Studio-Generator die Standardoptionen von CMake. Dabei
# gehen die Optimierung, NDEBUG und die Ausnahmebehandlung verloren: HiGHS rechnet dann etwa
# siebenmal so lange und räumt bei C++-Ausnahmen nicht auf. FORCE setzt sich gegen das Crate durch.
# Cargo bemerkt Änderungen an dieser Datei nicht: danach `cargo clean -p highs-sys` und
# `cargo clean --release -p highs-sys` ausführen, auch in älteren Checkouts ohne diese Datei.
set(CMAKE_C_FLAGS_RELEASE "/O2 /Ob2 /DNDEBUG" CACHE STRING "" FORCE)
set(CMAKE_CXX_FLAGS_RELEASE "/O2 /Ob2 /DNDEBUG /EHsc" CACHE STRING "" FORCE)
