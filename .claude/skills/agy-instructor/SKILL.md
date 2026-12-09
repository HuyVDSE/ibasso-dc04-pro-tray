---
name: agy-instructor
description: Use when implementing code in the iBasso DC04 Pro Tray repo by delegating to the Antigravity CLI (agy, model gemini-4-neon-medium, --dangerously-skip-permissions). Claude acts as instructor - writes the brief, runs agy, reviews the diff, verifies cargo checks, and commits. Triggers on "giao cho agy", "dùng antigravity impl", "instructor", or implementing a roadmap milestone (v0.x.0) from docs/roadmap.md.
---

# Instructor: giao việc cho Antigravity CLI

Claude là **instructor**: lập brief, chạy `agy` để viết code, review, kiểm thử và commit. `agy` là **implementer**, tuân theo mục "Quy tắc cho agent triển khai" trong `AGENTS.md` ở gốc repo (agy tự nạp file này). Không tự viết code tính năng thay agy, trừ sửa nhỏ khi review (vài dòng) và nói rõ với người dùng.

## Cấu hình cố định

```bash
AGY_FLAGS="--model gemini-4-neon-medium --dangerously-skip-permissions --output-format json"
```

- `--dangerously-skip-permissions` tự chấp thuận mọi tool call của agy. An toàn dựa vào: nhánh tính năng riêng, cây làm việc sạch trước khi chạy, quy tắc trong `AGENTS.md` (không commit/push/đổi nhánh, **không chạy `dc04-cli`/`dc04-tray` hay mở HID thật**), và review diff trước khi commit.
- Brief và log nằm trong `.agy/` (đã ignore trong `.git/info/exclude`, không commit).

## Quy trình

### 1. Chuẩn bị
1. Xác định đặc tả: mốc trong `docs/roadmap.md` và tài liệu liên quan trong `research/`. Byte lệnh phải lấy từ bundle web đã lưu (`local-web/assets/`) hoặc tài liệu research, không để agy tự đoán.
2. `git status --short` phải sạch. Tạo nhánh từ `main`: `git switch main && git switch -c feature/<slug>`.
3. Chia việc lớn thành các brief nhỏ, mỗi brief một thay đổi kiểm thử được (vd. protocol + test byte trước, device/worker/CLI sau, UI cuối).

### 2. Viết brief — `.agy/briefs/<slug>-<n>.md`
Brief tự đủ, tiếng Việt, gồm:
- **Mục tiêu:** 1–3 câu.
- **Đặc tả:** link mốc roadmap, bảng byte lệnh đầy đủ (mã lệnh, địa chỉ, thanh ghi, channel, giá trị) và nguồn.
- **Hiện trạng:** file + hàm liên quan (tên hàm, không số dòng), hành vi hiện tại.
- **Yêu cầu:** danh sách thay đổi cụ thể; quyết định thiết kế đã chốt (tên kiểu, chuỗi UI, chuỗi lệnh CLI).
- **Ngoài phạm vi:** những gì không được đụng.
- **Kiểm thử:** unit test cần thêm (test byte, transport giả cho lỗi từng report, chuyển trạng thái worker).

### 3. Chạy agy
Chạy nền (lâu hơn 2 phút là bình thường), ghi kết quả JSON:

```bash
agy -p "Đọc và thực hiện brief tại .agy/briefs/<slug>-<n>.md. Tuân thủ AGENTS.md. Kết thúc bằng báo cáo theo mục 'Báo cáo cuối'." \
  $AGY_FLAGS > .agy/runs/<slug>-<n>.json 2>.agy/runs/<slug>-<n>.err
```

Dùng Bash với `run_in_background: true`; chờ thông báo hoàn tất, không poll. Đọc `.agy/runs/<slug>-<n>.json`: trạng thái, báo cáo của agy và ID hội thoại.

### 4. Review (bắt buộc, không tin báo cáo của agy)
1. `git status --short` và `git diff`: mọi file đổi phải thuộc phạm vi brief. Có commit mới, đổi nhánh, file ngoài repo, sửa `Cargo.toml`/`Cargo.lock` ngoài brief, hoặc dấu hiệu agy đã chạy binary chạm HID → dừng, báo người dùng.
2. Đối chiếu từng byte report với bảng trong brief. Đối chiếu với nguyên tắc bất biến trong `AGENTS.md`.
3. Tự chạy lại và báo kết quả thật, kèm output lỗi:

```bash
cargo fmt --check --manifest-path tray/Cargo.toml
cargo test --locked --manifest-path tray/Cargo.toml
cargo clippy --locked --all-targets --manifest-path tray/Cargo.toml -- -D warnings
cargo build --locked --release --manifest-path tray/Cargo.toml
```

### 5. Lặp phản hồi
Có lỗi/thiếu thì gửi phản hồi cụ thể vào cùng hội thoại:

```bash
agy -r <conversation_id> -p "<danh sách lỗi cụ thể: file, hành vi sai, test lỗi + output>" \
  $AGY_FLAGS > .agy/runs/<slug>-<n>-r<k>.json
```

Tối đa ~3 vòng; vẫn không đạt thì dừng, tóm tắt cho người dùng và đề xuất hướng (tự sửa, chia nhỏ brief, đổi model).

### 6. Hoàn tất
1. Review đạt và kiểm thử qua → commit trên nhánh tính năng (message tiếng Anh, câu mệnh lệnh theo lịch sử repo, kèm dòng attribution theo hướng dẫn hệ thống).
2. Brief tiếp theo: quay lại bước 2.
3. Xong toàn bộ mốc → báo người dùng: nhánh, các commit, kết quả kiểm thử, những gì cần thử trên DAC thật (phản hồi HID, rút cáp giữa hai report, ảnh hưởng lên volume). Không tăng version hay phát hành trước khi kiểm chứng phần cứng. Merge vào `main` chỉ khi người dùng đồng ý.
