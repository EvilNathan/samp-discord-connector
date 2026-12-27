# Discord connector — Rust port (Fase 8)

> **Rust rewrite** for [samp-server-rust](https://github.com/NathanKanaeru/samp-rust),
> clean-room from the original `.inc` + public documentation (the original
> C++ source was not read). Pawn API backward compatible.
> Source: [`rust/crates/plugin-discord-connector`](rust/crates/plugin-discord-connector). 122 natives, 17 forwards (legacy API, exact subset of the samp-discord-api Rust crate it wraps), mock-tested.
> QA status and known limits: `rust/crates/plugin-discord-connector/QA-LEDGER.md`.
> Build: `cd rust && cargo build --release -p plugin-discord-connector`, or static-link
> via the server `plugin-discord-connector` feature.
>
> Credits: original by maddinat0r. Licence: MIT (see LICENSE, unchanged).
> Original documentation follows below.

---

# Discord connector plugin for San Andreas Multiplayer (SA:MP)

| AppVeyor CI | Total downloads | Latest release |
| :---: | :---: | :---: |
|  ![Build status](https://github.com/maddinat0r/samp-discord-connector/workflows/Build/badge.svg)|  [![All Releases](https://img.shields.io/github/downloads/maddinat0r/samp-discord-connector/total.svg?maxAge=86400)](https://github.com/maddinat0r/samp-discord-connector/releases)  |  [![latest release](https://img.shields.io/github/release/maddinat0r/samp-discord-connector.svg?maxAge=86400)](https://github.com/maddinat0r/samp-discord-connector/releases) <br> [![Github Releases](https://img.shields.io/github/downloads/maddinat0r/samp-discord-connector/latest/total.svg?maxAge=86400)](https://github.com/maddinat0r/samp-discord-connector/releases)  |  
-------------------------------------------------
**This plugin allows you to control a Discord bot from within your PAWN script.**

**How to install on an open.mp server**
-----------------------------------
1. Extract the contents of the archive to a directory, copy the file(s) in plugins into **COMPONENTS** if you do not do this, it will try to load as a SA:MP plugin instead.
2. Edit your configuration file (**config.json**) as follows:
   ```json
      "discord": {
         "bot_token": "MYBOTTOKEN"
      }
    ```
   Alternatively you can use the enviromental variable **DCC_BOT_TOKEN** to set the token instead. **DO NOT SHARE YOUR TOKEN WITH ANYONE**

How to install on a SA:MP server
--------------------------------
1. Extract the content of the downloaded archive into the root directory of your SA-MP server.
2. Edit the server configuration (*server.cfg*) as follows:
   - Windows: `plugins discord-connector`
   - Linux: `plugins discord-connector.so`
3. Add `discord_bot_token YOURDISCORDBOTTOKEN` to your *server.cfg* file, or set it in the environment variable `DCC_BOT_TOKEN` (__never share your bot token with anyone!__)

I am getting a intent error, how do I fix it?
---------------
If you're getting an intent error, you need to go to the [discord developer dashboard](https://discord.com/developers/applications) and select your bot.
Then, you need to go to your bot settings and activate your intents.

Build instruction
---------------
*Note*: The plugin has to be a 32-bit library; that means all required libraries have to be compiled in 32-bit and the compiler has to support 32-bit.
#### Windows
1. install a C++ compiler of your choice
2. install [CMake](http://www.cmake.org/)
3. install [Conan](https://conan.io)
4. clone this repository recursively (`git clone --recursive https://...`)
5. create a folder named `build` and execute CMake in there
6. build the generated project files with your C++ compiler

#### Linux
1. install a C++ compiler of your choice
2. install [CMake](http://www.cmake.org/)
3. install [Conan](https://conan.io)
4. clone this repository recursively (`git clone --recursive https://...`)
5. create a folder named `build` and execute CMake in there (`mkdir build && cd build && cmake ..`)
6. build the generated project files with your C++ compiler
