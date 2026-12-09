# Repository instructions

## GitHub release notes

Use `iBasso DC04 Pro Tray vX.Y.Z` as the release title. Compare the previous release tag with the release commit, then open the release body with short English bullets about what changed for users.

- `### features` for new capabilities and where to use them.
- `### enhancements` for improvements to existing behavior.
- `### fix` for the symptom and, when relevant, the condition that triggered it.

Use the lowercase headings above in that order and omit empty sections. Add `### breaking changes` or `### security` ahead of the regular sections when relevant. Keep each bullet to one change. Prefix it with a component such as `tray:` or `cli:` when that helps readers scan. Use backticks for commands and exact identifiers. For hardware changes, distinguish DAC readback from the last setting the app sent, and mention device or Windows limits when they affect use.

After the summary, include `## What's Changed` with merged PR titles, authors, and links when available. Keep dependency-only updates in that list unless they affect users. Include `## New Contributors` when there are first-time contributors. End with a `Full Changelog` link to the GitHub comparison between the previous and current release tags.

This format follows the [Seelen UI release notes](https://github.com/eythaann/Seelen-UI/releases/tag/v2.8.11).

## Quy tắc cho agent triển khai (Antigravity CLI `agy`)

Phần này dành cho agent viết code khi được **instructor** (Claude Code) giao việc qua brief trong `.agy/briefs/`. Instructor lập brief, review diff, chạy kiểm thử và commit. Bạn chỉ triển khai đúng brief.

Bạn đang chạy với `--dangerously-skip-permissions`: mọi lệnh đều được tự chấp thuận, không có ai xác nhận từng bước. Vì vậy các giới hạn dưới đây là bắt buộc, không phải gợi ý.

### Dự án

Tiện ích khay hệ thống Windows 11 bằng Rust để chỉnh volume và cài đặt của DAC USB iBasso DC04 Pro qua HID. Một package Cargo trong `tray/`.

| Đường dẫn | Vai trò |
| --- | --- |
| `tray/src/dc04/protocol.rs` | Dựng output report 17 byte (byte đầu là report ID `00`) và giải mã input report |
| `tray/src/dc04/mod.rs` | `Device`, các thao tác đọc/ghi, kiểu `Error`, test dùng transport giả |
| `tray/src/dc04/hid.rs` | Ghi report và chờ phản hồi khớp mã lệnh qua `hidapi` |
| `tray/src/worker.rs` | Thread `dc04-hid` sở hữu handle, trạng thái theo phiên (`epoch`), snapshot cho UI |
| `tray/src/win32/` | Icon khay, menu, popup Win32 vẽ bằng Direct2D |
| `tray/src/bin/dc04-cli.rs` | CLI kiểm chứng trên DAC thật |
| `docs/`, `research/` | Roadmap, thiết kế và nhật ký kiểm chứng phần cứng |

### Phạm vi

- Chỉ sửa những gì brief yêu cầu. Không refactor, đổi tên, format lại hay dọn dẹp code ngoài phạm vi.
- Brief mơ hồ hoặc mâu thuẫn với code hiện tại: chọn cách ít thay đổi nhất, an toàn nhất, rồi ghi rõ trong báo cáo cuối.
- Không sửa `AGENTS.md`, `.claude/`, `.agy/briefs/`, `docs/`, `research/`, `local-web/`, trừ khi brief yêu cầu rõ.
- Không đổi `version` trong `tray/Cargo.toml`.

### Git

- Làm việc trên nhánh instructor đã checkout sẵn. **Không** `git switch`/`checkout` sang nhánh khác, không tạo nhánh.
- **Không commit, không merge, không rebase, không push, không tag.**
- Không chạy `git reset --hard`, `git clean`, `git stash`, `git checkout -- <file>` hoặc lệnh nào làm mất thay đổi chưa commit.

### Lệnh được phép và bị cấm

- Được chạy: các lệnh `cargo` trong mục kiểm thử bên dưới, `cargo check`, các lệnh đọc file và tìm kiếm.
- **Tuyệt đối không chạy `dc04-cli`, `dc04-tray` hay bất kỳ chương trình nào mở hoặc ghi HID tới thiết bị thật.** Lệnh sai có thể đổi gain, output mode hay volume của tai nghe đang đeo. Chỉ kiểm thử bằng transport giả trong unit test.
- Không thêm hoặc nâng dependency, không sửa `Cargo.lock`, trừ khi brief cho phép rõ.
- Không xóa file ngoài phạm vi brief; không ghi bất cứ thứ gì ngoài thư mục repo. Không gọi mạng.

### Nguyên tắc sản phẩm bất biến

1. **Chỉ ghi khi người dùng chủ động.** Không tự gửi lệnh ghi khi khởi động, khi cắm lại DAC hay để bù lần ghi lỗi. Không tự lặp lại lệnh sau lỗi.
2. **Phân biệt readback với lần gửi cuối.** Cài đặt chưa có phép đọc lại hiển thị “Unknown” ở phiên mới và “Last sent” sau khi đủ phản hồi. Không hiển thị giá trị chưa xác nhận như trạng thái thực của DAC.
3. **Theo phiên.** Mọi yêu cầu mang `epoch`; kiểm tra phiên trước mỗi report và khi công bố kết quả. Rút/cắm hoặc lỗi I/O vô hiệu hóa yêu cầu đang chờ và kết quả đến muộn.
4. **Lỗi giữa chừng phải nói rõ.** Khi lỗi ở report thứ hai, báo report thứ nhất đã có phản hồi và hai kênh có thể lệch.
5. Byte lệnh chỉ lấy từ brief hoặc tài liệu trong `research/`. Không tự đoán mã lệnh, địa chỉ hay giá trị.

### Quy ước code

- Rust edition 2024, theo phong cách sẵn có của file đang sửa. Chuỗi hiển thị trên UI và CLI bằng tiếng Anh.
- Logic thuần (dựng report, chuyển trạng thái) đặt ở chỗ unit test được, không phụ thuộc Win32 hay HID thật.
- UI thread không gọi HID; mọi giao dịch đi qua worker.
- Không dùng `unwrap()` mới trên dữ liệu từ thiết bị.

### Kiểm thử bắt buộc trước khi báo xong

Chạy theo thứ tự từ thư mục gốc repo, sửa lỗi cho tới khi qua:

```powershell
cargo fmt --manifest-path tray/Cargo.toml
cargo test --locked --manifest-path tray/Cargo.toml
cargo clippy --locked --all-targets --manifest-path tray/Cargo.toml -- -D warnings
cargo build --locked --release --manifest-path tray/Cargo.toml
```

Hành vi mới phải có unit test: test byte cho mọi report mới và test transport giả cho lỗi ở từng report. Không sửa hoặc xóa test cũ chỉ để cho qua. Test cũ sai vì hành vi đổi có chủ đích theo brief thì sửa và ghi rõ trong báo cáo.

### Báo cáo cuối

Kết thúc bằng báo cáo ngắn (tiếng Việt) theo đúng mục:

1. **Đã làm:** danh sách file đã sửa/tạo, mỗi file một dòng mô tả.
2. **Kiểm thử:** từng lệnh đã chạy và kết quả (qua/lỗi, số test). Không ghi "đã qua" cho lệnh chưa chạy.
3. **Lệch khỏi brief:** chỗ nào làm khác hoặc chưa làm, và lý do.
4. **Cần instructor quyết định:** câu hỏi mở, rủi ro phát hiện được, những gì cần thử trên DAC thật.
