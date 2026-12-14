# Kiểm chứng v0.7.0 · Hiển thị thay đổi từ nút vật lý

Checklist thử trên DAC thật cho nhánh `feature/v0.7.0-button` (commit `09282e6`, `d2ae875`, `830c297`). Điền cột **Kết quả** bằng `Đạt`, `Lỗi` hoặc ghi chú ngắn. Dán log CLI vào mục Phụ lục.

## Cách app hoạt động (để biết cần quan sát gì)

- Khi popup **đóng**, worker chờ input report liên tục, mỗi lần tối đa 100 ms (`LISTEN`). Bước chờ này chỉ đọc, không gửi report nào.
- Report `FE 01` ở byte 4–5 của input 32 byte được coi là sự kiện nút. Worker đọc volume sau 120 ms không có sự kiện mới (`BUTTON_QUIET`), hoặc muộn nhất 400 ms sau sự kiện đầu tiên khi đang giữ nút (`BUTTON_MAX_DELAY`).
- Lớp hiển thị chỉ hiện `DC04 Pro · N/99` khi nấc đọc lại **khác** nấc đã biết. Nấc 0 hiện `Muted`, nấc 100 hiện `Max`.
- Khi popup **mở**, worker bỏ qua sự kiện nút. Popup tự cập nhật bằng vòng đọc sẵn có.
- Lệnh ghi từ app (slider, phím tắt, cài đặt) được ưu tiên trước lần đọc do nút.

## Chuẩn bị

| #   | Việc                                                                                | Kết quả                               |
| --- | ----------------------------------------------------------------------------------- | ------------------------------------- |
| P1  | Ghi phiên bản Windows (`winver`), FPGA (`dc04-cli fpga`), commit đang build         | Windows 11 26H2, FPGA byte `0x58`, commit `d2ae875` |
| P2  | Build release: `cargo build --locked --release --manifest-path tray/Cargo.toml`     | đạt |
| P3  | **Tháo tai nghe** hoặc đặt volume ≤ 20 trước mọi bước chạm đầu dải                  | đạt |
| P4  | Mở Task Manager, tab Details, thêm cột CPU time cho `dc04-tray.exe`                 |                                       |
| P5  | Khi chạy `dc04-cli watch`, thoát tray để hai tiến trình không cùng chờ input report |                                       |

## A. Giao thức nút (CLI, chỉ đọc)

| #   | Bước                                                                  | Mong đợi                                                                                              | Kết quả       |
| --- | --------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------- | ------------- |
| A1  | `dc04-cli watch --seconds 30`, bấm Vol+ một lần                       | Có dòng `button: [...]` với `FE 01` ở byte 4–5, cuối log `button events: 1` hoặc nhiều hơn            | đạt           |
| A2  | Như A1, bấm Vol− một lần                                              | Như A1. Ghi lại payload Vol+ và Vol− có khác nhau không                                               | đạt           |
| A3  | Bấm một lần, đếm số report `button`                                   | Ghi số report cho mỗi lần bấm (1 hay 2: nhấn và nhả?)                                                 | 1             |
| A4  | Giữ Vol+ khoảng 2 giây                                                | Ghi khoảng cách giữa các report khi giữ (ms)                                                          | 108ms         |
| A5  | Không bấm gì trong 30 giây                                            | `Reports: 0`. Nếu có report `other`, dán payload vào Phụ lục                                          | đạt           |
| A6  | `dc04-cli watch --seconds 30 --read`, bấm Vol+ 3 lần cách nhau 1 giây | Mỗi lần có `Volume after button: N`, N tăng đúng một nấc mỗi lần                                      | đạt           |
| A7  | Như A6 nhưng bấm nhanh liên tiếp 5 lần                                | Số đọc cuối khớp `dc04-cli get` chạy ngay sau đó                                                      | đạt           |
| A8  | Bấm nút Gain hoặc nút khác ngoài volume (nếu DAC có)                  | Ghi lại có ra `FE 01` không. Nếu có, app sẽ đọc volume thừa nhưng không hiện overlay vì nấc không đổi | dac ko có nút |

## B. Overlay khi popup đóng

| #   | Bước                                                  | Mong đợi                                                                             | Kết quả        |
| --- | ----------------------------------------------------- | ------------------------------------------------------------------------------------ | -------------- |
| B1  | Mở tray, đóng popup, bấm Vol+ một lần                 | Overlay `DC04 Pro · N/99` hiện trong khoảng 0,5 giây, N khớp `get`                   | đạt            |
| B2  | Bấm Vol− một lần                                      | Overlay hiện N−1                                                                     | đạt            |
| B3  | Bấm nhanh 5 lần                                       | Overlay cập nhật tới nấc cuối, không kẹt ở nấc giữa. Đối chiếu bằng popup hoặc `get` | đạt            |
| B4  | Giữ Vol+ khoảng 2 giây                                | Overlay cập nhật trong lúc giữ (khoảng mỗi 400 ms) và dừng ở đúng nấc cuối           | đạt            |
| B5  | Giảm về đáy dải bằng nút                              | Overlay hiện `1/99` hoặc `Muted`. Ghi lại DAC có xuống nấc 0 không                   | giữ ở mốc 1/99 |
| B6  | Tăng lên đỉnh dải bằng nút (**đã tháo tai nghe**)     | Overlay hiện `99/99` hoặc `Max`. Ghi lại DAC có lên nấc 100 không                    | đạt            |
| B7  | Ở đáy hoặc đỉnh, bấm tiếp cùng chiều                  | Không hiện overlay vì nấc không đổi                                                  | đạt            |
| B8  | Overlay đang hiện, click vào cửa sổ khác hoặc gõ phím | Overlay không lấy focus, không chặn thao tác                                         | đạt            |

## C. Không hiện trùng, không xung đột với app

| #   | Bước                                                                | Mong đợi                                                                        | Kết quả |
| --- | ------------------------------------------------------------------- | ------------------------------------------------------------------------------- | ------- |
| C1  | Popup đóng, dùng phím tắt tăng một nấc                              | Overlay hiện **một lần**. Ghi lại DAC có phát `FE 01` khi app ghi không         | đạt     |
| C2  | Bấm nút DAC rồi bấm phím tắt trong vòng 100 ms                      | Nấc cuối đúng. Không có overlay hiện nấc cũ sau nấc mới                         | đạt     |
| C3  | Giữ nút DAC trong khi bấm phím tắt liên tục                         | Không lỗi, không treo. Nấc cuối khớp `get`                                      | đạt     |
| C4  | Mở popup, bấm nút DAC                                               | Không có overlay. Slider popup cập nhật theo nấc mới                            | đạt     |
| C5  | Bấm nút DAC rồi mở popup ngay (trong 120 ms)                        | Không có overlay hiện sau khi popup đã mở                                       | đạt     |
| C6  | Đóng popup, bấm nút ngay                                            | Overlay hoạt động lại bình thường                                               | đạt     |
| C7  | Đổi Gain, Output Mode, Filter, Eco trong popup, đóng popup, bấm nút | Cài đặt vẫn giữ “Last sent”, chỉ volume đổi                                     | đạt     |
| C8  | Balance lệch (ví dụ R3), popup đóng, bấm nút                        | Ghi lại overlay hiện gì và trạng thái balance sau đó. Không được ghi đè balance | đạt     |

## D. Rút/cắm, sleep/wake

| #   | Bước                                                                   | Mong đợi                                                                             | Kết quả |
| --- | ---------------------------------------------------------------------- | ------------------------------------------------------------------------------------ | ------- |
| D1  | Popup đóng, rút DAC                                                    | Tray báo mất kết nối, không có overlay, không lỗi lặp                                | đạt     |
| D2  | Cắm lại, đợi tray nhận DAC, bấm nút                                    | Overlay hoạt động lại. Lần đọc đầu sau khi cắm **không** hiện overlay                | đạt     |
| D3  | Bấm nút rồi rút cáp ngay trong khoảng 120–400 ms                       | Không có overlay muộn từ phiên cũ. Cắm lại hoạt động bình thường                     | đạt     |
| D4  | Giữ nút trong khi rút cáp                                              | Như D3                                                                               | đạt     |
| D5  | Sleep máy (Start → Sleep) khoảng 1 phút, wake, bấm nút                 | Overlay hoạt động. Không cần khởi động lại tray                                      | đạt     |
| D6  | Sleep, đổi volume bằng nút trong lúc máy ngủ (nếu DAC còn nguồn), wake | Không có overlay khi wake. Popup hiện đúng nấc mới                                   | đạt     |
| D7  | Khóa màn hình (Win+L), bấm nút, mở khóa                                | Ghi lại overlay có hiện trên màn hình khóa không. Tray vẫn hoạt động sau khi mở khóa | đạt     |
| D8  | Rút DAC, để tray chạy 2 phút không có DAC                              | CPU gần 0, không có lỗi tích lũy                                                     | đạt     |

## E. Chi phí chạy nền

| #   | Bước                                                                                 | Mong đợi                                                       | Kết quả |
| --- | ------------------------------------------------------------------------------------ | -------------------------------------------------------------- | ------- |
| E1  | Popup đóng, không bấm gì trong 10 phút. Ghi CPU time của `dc04-tray.exe` đầu và cuối | Ghi % CPU trung bình. Ngưỡng đề xuất: < 0,1%                   | đạt     |
| E2  | Như E1 nhưng có phát nhạc qua DAC                                                    | Không có tiếng click hoặc rè do vòng chờ input. Ghi CPU        | đạt     |
| E3  | Như E1 với popup mở                                                                  | Ghi CPU để so với E1                                           | đạt     |
| E4  | Process Explorer, tab Threads: thread `dc04-hid` lúc rảnh                            | Ghi số context switch/giây (dự kiến khoảng 10/s do chờ 100 ms) | đạt     |
| E5  | Đo độ trễ từ lúc bấm nút tới lúc overlay hiện (quay video điện thoại hoặc ước lượng) | Ghi số ms. Ngưỡng đề xuất: < 500 ms                            | đạt     |

Nếu E1 hoặc E2 không đạt, theo roadmap: giữ tính năng ở giai đoạn thử nghiệm (ví dụ tùy chọn mặc định tắt) và nêu trong release notes.

## F. Popup Acrylic (commit `830c297`)

Thử bằng bản build từ `830c297` trở về sau. Không đổi volume hay cài đặt DAC, chỉ xem cách vẽ.

| #   | Bước | Mong đợi | Kết quả |
| --- | ---- | -------- | ------- |
| F1  | Theme tối, Transparency effects bật, mở popup | Nền quanh các thẻ mờ thấy màn hình phía sau. Góc bo, có viền và bóng. Chữ tiêu đề và trạng thái rõ | đạt |
| F2  | Đổi sang theme sáng khi popup đang mở (Settings → Personalization → Colors) | Popup đổi màu ngay, không cần mở lại. Không còn vệt màu cũ | đạt |
| F3  | Tắt Transparency effects khi popup đang mở | Popup chuyển về nền đặc, góc vẫn bo, không có viền đen hay mảng trong suốt | đạt |
| F4  | Bật lại Transparency effects | Acrylic quay lại | đạt |
| F5  | Bật tương phản cao (Left Alt + Left Shift + Print Screen) | Nền đặc theo màu hệ thống, không có Acrylic. Tắt tương phản cao, popup trở lại bình thường | đạt |
| F6  | DPI 150% (Settings → Display → Scale), mở popup | Thẻ, slider, chữ không bị cắt hoặc lệch. Không có khoảng đen ở mép | đạt |
| F7  | Kéo slider, đổi Gain và Balance khi Acrylic đang bật | Slider và nút vẽ đúng, không nhấp nháy, không có nền đen sau control | đạt |
| F8  | Mở popup trên nền cửa sổ sáng rồi trên nền cửa sổ tối | Chữ ngoài thẻ (tiêu đề, trạng thái) vẫn đọc được trên cả hai nền | đạt |

## Kết luận

| Hạng mục                              | Trạng thái |
| ------------------------------------- | ---------- |
| DAC phát sự kiện nút qua HID          | đạt        |
| Overlay đúng nấc, không trùng         | đạt        |
| Rút/cắm và sleep/wake an toàn         | đạt        |
| Chi phí nền chấp nhận được            | đạt        |
| Popup Acrylic ở mọi theme và DPI      | đạt        |
| Phát hành v0.7.0 hay giữ ở thử nghiệm | phát hành  |

## Phụ lục · Log

```text
(dán output dc04-cli watch và ghi chú ở đây)
```
