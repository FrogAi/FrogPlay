# How Opus is built for the dongle. CMake makes a path of CC in the file beside this one, and loses half of it
set(CMAKE_AR /usr/bin/arm-linux-gnueabihf-ar)
set(CMAKE_C_COMPILER zig cc)
set(CMAKE_SYSTEM_NAME Linux)
set(CMAKE_SYSTEM_PROCESSOR arm)
