# Servers on the Internet

What it takes to join the servers that people still run for the original game. Researched on 26 December 2026. Back then we didn't contact any game server, account service or list of servers. Later contacts have a date below.

**In short:** it looks possible. The login of today's servers runs as ordinary script commands over the messages we already have. Our program had neither that login nor the servers' check of a player's files. Both work now against servers of our own. Real servers accepted us on 27 December 2026, see below. You also need an account, and we should ask the people who run the service first.

## Where this comes from

- **The original program**, read by disassembly. Numbers such as `0x6a2c30` are places in it.
- **TribesNext patch RC2a**, the copy in `original/`. We unpacked and read it, and ran nothing. It changes only three places of the game's network code (`0x5c0dde`, `0x5c0f1d`, `0x5c3a35`). The first two drop limits on which addresses may join a local game, and the third is a hook that loads its library. The format of the messages is untouched.
- **19 recordings** of real games, mostly around 20 years old.
- **Public pages**, listed at the end.

The patch is under a licence that forbids copying it beyond its terms. Two of its files (`crypto.rb` and `certstore.rb`) are under the GPL. We describe what they do in our own words and copy neither into this repository. This is no legal advice.

## Who runs it

The original login service has closed. [TribesNext](https://www.tribesnext.com) replaced it and has run the accounts and the list of servers since January 2009. It is free, and expects version 25034, which is ours.

We found no statement about other programs that use the service, neither for nor against.

## How a player joins

1. **The connection** is the one we have, protocol 51, without the flag for a login.
2. **The login** follows as script commands. The server holds the player back until it is done, for 15 seconds at most.
3. **Loading** is the same as on a local network, plus the check of the files.

### The login

An account is a certificate: name, number, two public numbers of an RSA key, and a signature by TribesNext. The matching private number stays with the player, encrypted with the password. A game server checks the signature by itself and asks nobody.

| Step | From | Command | Content |
|---|---|---|---|
| 1 | server | `t2csri_pokeClient` | A text with its version |
| 2 | player | `t2csri_sendCertChunk` | The certificate, in pieces of 200 letters |
| 3 | player | `t2csri_sendChallenge` | A random number of 64 bits, then the server's address, both in hexadecimal |
| 4 | server | `t2csri_getChallengeChunk` | The player's text, a random number of its own and the player's address, encrypted for the player's key, in pieces of 200 |
| 5 | server | `t2csri_decryptChallenge` | That was all |
| 6 | player | `t2csri_challengeResponse` | The part of the server, decrypted |

- The player must check that its own text comes back before it answers. Otherwise a server could use it to decrypt anything.
- The encryption is plain RSA without padding. Private numbers are encrypted with RC4 and SHA-1. That is weak by today's standards, but it is what the servers speak. A password for this account shouldn't be used elsewhere.
- Servers may also know clans, through a second certificate. It is optional.

**Our program does this since version 0.2.27**, in `login.rs`. Start with `-online`, and the login window of the original opens the account.

- `public.store` has one line per account: the certificate, with tabs between its five parts. `private.store` has the name, then a SHA-1 sum of the private number, a colon and that number encrypted with RC4. The key is the SHA-1 sum of the password followed by the first sum, as text. The first 2048 bytes of the RC4 stream aren't used.
- A private number with an odd count of digits is stored with a wrong end. Like the patch, we try all ends until the sum fits.
- We answer once per question, only if our own text comes back, and after a random pause.
- The player's address, which the server sends along, isn't compared. We would have to ask a website for our own address first. The server does compare its address, and that is what keeps another server from passing our login on.
- Neither the password nor the private number is written anywhere or sent to anyone. But scripts can read the password while the game runs, since the original's login window keeps it in `$LoginPassword`. Only use mods that you trust.

The patch from 2025 adds a second login with protocol 52. [Its author writes](https://www.tribesnext.com/forum/discussion/comment/30376) that the older one still works with new servers, unless a server demands the new one. We don't know how many do.

### The check of the files

After the datablocks, the server asks for a checksum with `CRCChallengeEvent`. Without an answer the loading never goes on.

- The question has a seed, a number that isn't used, the sequence of the mission, and a flag for textures (`0x6a2c30`). It comes when the player has the last datablock (`0x5ffa60`).
- The player goes through datablocks 0 to 2047 in order (`0x440580`). It continues a CRC-32 over the shape file of each `ShapeBaseData` that has one, and adds up the sizes. If the flag is set, the textures of the shape follow, as `.png` and `.bm8`, but not for `PlayerData`. Players can wear skins of their own.
- The CRC starts with the seed and leaves out the usual last step, the complement.
- The answer has the checksum plus the sum of sizes, the sum, and the sequence.
- If it is wrong, the server drops the player after a random time of up to two minutes, without a reason (`0x6a2e60`). It still lets the player go on until then.
- Shapes with `computeCRC` have a sum of their own in the datablock. If that differs, the player's program leaves by itself and says which shape it is (`0x5e4600`).

**Our program does all of this since version 0.2.26**, as a player and as a server. What confirms it:

- The original's own code gives the same numbers for the 165 files of a Katabatic match, and for 1,407 with textures. It ran in a CPU emulator, where we only replaced the reading of files and the search for objects.
- 1,274 sums in the datablocks of the recordings, for 66 shapes, equal those of the files from the installer. So those servers had the same shapes as we do.
- 4 of the 12 recordings with protocol 51 contain the question, always without textures. The answer isn't recorded, since recordings only hold what the server sent.

A server with a mod can have datablocks whose shapes we lack. Then we get dropped, like anyone else without the mod.

`wire.txt` was missing the flag at the end of the question. No recording showed it: the flag is 0, and nothing follows in those packets.

## How a player finds a server

`http://master.tribesnext.com/list` gives one address with a port per line, over plain HTTP. The program then asks each server itself with messages 14 and 18, which we already have. `listing.rs` does this since version 0.2.44, after the user agreed. On 27 December 2026 the list had 35 servers, and all of them answered both messages. So real servers understand our questions, and we understand their answers.

An address is enough to join, so the list can wait.

## How a player gets an account

| Way | What it means |
|---|---|
| Copy `public.store` and `private.store` from an installed Tribes 2 | Works for people who have played with the patch. Our program contacts nobody |
| Fetch an existing account by name and password | Our program would talk to the account service. The password itself isn't sent, only a value made from it |
| Make a new account | Only TribesNext can sign one. Our program can ask for it since version 0.2.42 |

### How an account is made

This follows from reading the scripts of the patch RC2a, from 2009. We ran nothing and copied no code. The patch from 2025 may do it differently.

1. `GET /auth` from `www.tribesnext.com` over plain HTTP. The answer is a line with the address of the account service, a tab, and a signature over the SHA-1 sum of the address.
2. Each question to the service is one line over TCP, on a connection of its own. The service doesn't say when it is done. The patch hangs up 0.7 seconds after the last line.

| Question | Answers |
|---|---|
| `NAME`, name | `SUCCESS`, `TAKEN`, `INVALID`, `TOOSHORT`, `TOOLONG` |
| `SIGN`, name, exponent, modulus, locked private number, proof, signature | The certificate, or `REJECTED`, `INVALIDNAME`, `SIGNERROR` |
| `RECOVER`, name, time, sum | `CERT:` and `EXP:` lines, or an error. We don't use this yet |

- Tabs stand between the fields, and numbers are hexadecimal. The locked number looks as in `private.store`. The proof is the SHA-1 sum of `3.14159265`, the name in small letters and the password. The signature covers everything from the name to the proof, and shows that the player has the key.
- A comment in the patch says that `REJECTED` means an account from the same address in the last week, or five in total.
- Whoever listens to the connection, and the service itself, can try passwords against the proof and the locked number. So the password must be one that isn't used elsewhere.

**Our program** checks the signature on the address and on the certificate, and that the certificate has our name and key. macOS makes the key, with 1,024 bits, the longest that the patch offers. If the answer to `SIGN` is missing or wrong, the account may exist all the same, so the key goes to `private.store` and the player is told. A minute has to pass between attempts, nothing is tried again by itself, and the program forgets the service when the login window closes. Before it asks for anything, it tries whether `public.store` and `private.store` can be written. A new account that can't be saved stays in memory until submitting again, logging in or leaving saves it. If the player leaves the game after `SIGN` was sent, the program waits for the answer and keeps it. If it is killed in that moment, the key is lost.

**The public key of the service** is in the patch. Its installer adds a library, `apotheosis.dll`, which joins the key into the code of the signature check when the game starts. The exponent is 3. The modulus has 4,096 bits and lies as 512 raw bytes at file offset `0x2641` of the library (`0x61e44441` in memory). The bytes have the SHA-256 sum `08e6b413ee90fb600cd4b74e4316f1bd637559d109f4c9279938b98107bad1b8`. The same key signs the address and the certificates. Two more keys beside it check updates and "delegations", by the names of their functions. On 27 December 2026 we asked `/auth` for the address, `tribesnext.thyth.com:60659`, and its signature fits this key. The service answered `AVAIL` with `AVAIL` and left the connection open.

**Permission.** The maintainer of TribesNext agreed on Discord, as the user told us on 27 December 2026, that we make our own version of the registration, as long as we don't flood the server or try to exploit it. The user made the first account this way on the same day, at the first attempt.

## What we have

| Part | State |
|---|---|
| Connection, protocol 51 | Works between our copies and with two real servers |
| Reading what a server sends | Every packet of 19 recordings |
| Asking servers what goes on | Works with real servers |
| Commands in both directions | Works |
| Moves, prediction, loss and delay | Works in tests |
| Login | Works against a test server and with two real servers |
| Making an account | Works against a service of ours. Another program confirmed the numbers in our request. The real one made an account on 27 December 2026 |
| Check of the files | Works, compared with the original's own code |
| Addresses outside the local network | Joined only after the player says yes, `trust.rs` |
| Protection from a server that means harm | See below |
| List of servers | Works, all 35 answered on 27 December 2026 |
| Maps and mods | A server's files must be installed. Missing ones are reported |

## Servers that mean harm

A server is a stranger's program, and we read whatever it sends. This is what stands in its way since version 0.2.28:

- **Nothing without your yes.** `Net` sends packets only to the local network and to the one server that you agreed to, and reads packets only from those. Servers on TribesNext's list are asked about themselves, and only answers to that are read.
- **Damaged and extreme packets.** A million packets of noise go through the reader in each run of the tests. `nothing_that_arrives_stops_the_game` plays 32 whole games with drawing, in which one side gets packets with flipped bits or well-formed ones with extreme numbers, and texts such as `../../../etc/passwd`. We ran several hundred more while writing it. None crashed or got stuck. That is no proof, only the lack of a counterexample.
- **Memory.** You leave a server when its texts, variables and objects grow by more than 300,000, or when 2,000 of our answers wait for a confirmation. Four real matches grew by less than 3,000 in the four minutes that we measured. Very long texts could still take a few hundred megabytes before that, and lines of chat aren't counted.
- **Files.** Names from a server lead only to files of the game and of `user/NAME`. The keys of an account lie outside of those.
- **Script functions.** As in the original, a server can call every function whose name starts with `clientCmd`, 88 in the original scripts, and nothing else directly. We add the three questions of the TribesNext login. Mods can add more, so a careless mod can open a door.
- **Texts that become code.** The original's lobby writes the number of a player, as the server sent it, into the code of the **Yes** button for kicking or banning. A server could send a piece of script instead. We remember texts from servers that call a function or set a variable, and a button that contains one doesn't run. This covers whole texts. A script that takes a text apart and puts the pieces together as code would get past it, and we found none in the original.

Web links do nothing, since the program can't open web pages yet. When it can, links from servers need a question as well.

No independent person has reviewed this.

## What we don't know

- Whether a long match has errors that don't show in the game. On 27 December 2026 the user joined two servers, "PyroLAN Tribes 2" twice and "Fission Core | CTF" once, and reported that everything worked. The terminal showed the whole way into the game each time, and no packet that we couldn't read. There is no log of the packets, and we don't know how long each visit was. On 28 December 2026 the user played on the bots server until the map ended, and the next map loaded without a problem. There is no log of that either.
- How many servers and players there are today, and what they run. The [handbook](https://modding.tribes2wiki.com/07-community-patches/tribesnext-qol) names Classic with later changes, and we only have the version from the installer.
- Whether servers have checks of their own in their scripts.
- The bits of protocol 52.

## Sources

- [TribesNext](https://www.tribesnext.com)
- [Technical Overview](https://www.tribesnext.com/forum/discussion/718/technical-overview), about accounts and certificates
- [The patch of 2025](https://www.tribesnext.com/forum/discussion/comment/30376) and [the list of servers](https://tribesnext.com/forum/discussion/comment/30037), in the TribesNext forum
- [wonemu](https://github.com/internectual/wonemu), an independent program with the same login, MIT licence
- [t2_server_query_elixir](https://github.com/amineo/t2_server_query_elixir), asks servers about their game, MIT licence
- [Modding handbook](https://modding.tribes2wiki.com/07-community-patches/tribesnext-qol)
