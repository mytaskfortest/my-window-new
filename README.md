# My Window

Windows (64-bit) এর জন্য হালকা remote desktop app। এটি [RustDesk](https://github.com/rustdesk/rustdesk) 1.5.5 (commit `c3ba6f9b8e82266c839e86d104966ec568eb5f5f`) এর পরিবর্তিত সংস্করণ, December 2026। RustDesk-এর সাথে এর কোনো আনুষ্ঠানিক সম্পর্ক নেই।

## ব্যবহার

- **Temporary access:** app খুললে ID আর একবারের password দেখাবে। কেউ একবার ঢুকলে, বা ৩০ মিনিট পার হলে, password বদলে যায়।
- **Permanent access:** app install করে "Set permanent password" চাপুন (কমপক্ষে ১২ অক্ষর)। এরপর approval ছাড়াই ঢোকা যাবে। Password-এর পাশের কলম চিহ্ন থেকে 2FA চালু করা যায়।
- **বন্ধ PC চালু করা:** পিসির card-এর menu থেকে **WOL**। যে PC থেকে চাপছেন সেটি একই network-এ থাকতে হবে, আর বন্ধ PC-র BIOS ও Windows-এ Wake-on-LAN চালু থাকতে হবে।

## Build

GitHub-এর **Actions → Build My Window (Windows x64)** থেকে `MyWindow-x64` নামিয়ে নিন। `v` দিয়ে শুরু tag (যেমন `v1.0.0`) push করলে Releases-এ exe যোগ হয়।

## RustDesk থেকে যা বদলেছে

- `src/branding.rs`: নাম, default setting, password-এর ন্যূনতম দৈর্ঘ্য
- `src/temporary_password_expiry.rs`: temporary password-এর মেয়াদ
- `src/ui/`: রং ও permanent password button; `res/`: icon
- `.github/workflows/build-windows.yml`: 64-bit Sciter build

## License

[AGPL-3.0](LICENCE)। Original copyright © Purslane Tech Pte. Ltd. এই app কাউকে দিলে তাকে এই source code পাওয়ার সুযোগও দিতে হবে।

This application uses Sciter Engine (http://sciter.com/), copyright Terra Informatica Software, Inc.
