# Roadmap iBasso DC04 Pro Tray

Bản đã phát hành mới nhất là v0.7.0. App có popup chỉnh volume phần cứng từ 1–99, tự nhận lại DAC khi cắm lại, tùy chọn chạy cùng Windows, chọn Gain Level, Output Mode, Digital Filter, Channel Balance, Eco Mode ngay trong popup, chỉnh volume bằng phím tắt toàn cục và thấy mức volume khi bấm nút trên thân DAC. Popup dùng nền Acrylic của Windows 11. Mỗi mốc tính năng mới tăng số giữa và bắt đầu ở v0.x.0. Các bản v0.x.y với y ≥ 1 dành cho sửa lỗi hoặc cải tiến nhỏ của mốc đó. Thứ tự ưu tiên là các cài đặt DAC dùng chung cách ghi với gain, sau đó tới phím tắt dùng hằng ngày, rồi mới tới những điều khiển cần đường ghi mới.

| Mốc | Người dùng làm được gì? | Điều kiện để phát hành | Trạng thái |
| --- | --- | --- | --- |
| v0.2.0–v0.2.1 | Chọn Gain Level Low, Mid, High trong popup | Hai phản hồi HID khớp cho mỗi mức, volume không đổi | Đã phát hành |
| v0.2.2 | Popup vẽ bằng Direct2D/DirectWrite, theo theme và màu accent Windows, hỗ trợ tương phản cao | Không thay đổi hành vi volume và gain, kiểm tra DPI 100% và 150% | Đã gộp vào v0.3.0 |
| v0.3.0 | Chọn Output Mode và Digital Filter trong popup | Mỗi lựa chọn có đủ phản hồi HID, volume trước/sau giống nhau | Đã phát hành |
| v0.4.0 | Chỉnh volume bằng phím tắt và thấy mức DAC vừa xác nhận | Phím tắt và lớp hiển thị hoạt động khi popup đóng, kể cả sau khi cắm lại DAC | Đã phát hành |
| v0.5.0 | Chỉnh Channel Balance và vẫn chỉnh được volume khi balance lệch | Mọi đường ghi volume giữ đúng balance, đọc lại khớp cả hai kênh | Đã phát hành |
| v0.6.0 | Bật/tắt Eco Mode | Đường ghi mới được kiểm chứng trên DAC thật | Đã phát hành |
| v0.7.0 | Thấy mức volume khi bấm nút trên thân DAC. Popup có nền Acrylic của Windows 11 | Đọc đúng thay đổi khi popup đóng với chi phí chạy nền chấp nhận được. Popup Acrylic đúng ở theme sáng/tối, khi tắt transparency, tương phản cao và DPI 150% | Đã phát hành |
| v0.8.0 | Chọn tai nghe trong menu để áp dụng volume và mức trần đã lưu | Mọi đường chỉnh volume trong app đều tuân theo trần đang chọn | Dự kiến |

## Quy ước chung cho cài đặt DAC

Các điều khiển nằm ngay dưới thanh volume trong popup mở bằng chuột trái. Mục **DAC Settings** trong menu chuột phải mở cùng popup. Phạm vi điều khiển dựa trên giao diện web DC04 PRO trong ảnh người dùng cung cấp và bundle web đã lưu ([index-DLTNBGaH.js](../local-web/assets/index-DLTNBGaH.js)). Bản web khai báo `persistsSettings: false` cho DC04 Pro và luôn hiển thị giá trị mặc định khi kết nối, không đọc lại từ DAC.

| Điều khiển | Cách web ghi | Thanh ghi | Giá trị (hex) | Mốc |
| --- | --- | --- | --- | --- |
| Gain Level | Hai `writeReg`, địa chỉ `0x60` rồi `0x62` | `0x08` | Low `00`, Mid `20`, High `31` | v0.2.0 |
| Output Mode | Như gain | `0x0B` | Normal `1C`, Boost `1E` | v0.3.0 |
| Digital Filter | Như gain, channel 0 | `0x09` | Fast `42`, Slow `C2`, LD Fast `02`, LD Slow `82`, NOS `22`. Web xếp thứ tự Fast, LD Slow, LD Fast, Slow, NOS | v0.3.0 |
| Channel Balance | Lệch mã suy hao volume trái/phải qua `computeChannelHw` | `0x10`/`0x11` và các lệnh volume | L10 đến R10, điểm giữa 0-0 | v0.5.0 |
| Eco Mode | `writeCustomReg` lệnh `0x19`, rồi `writeReg2` tới `0xA2` thanh ghi `0x12` | `0x12` | Off `00`, On `20` | v0.6.0 |

1. **Trạng thái dùng chung.** Gain, Output Mode, Digital Filter và Eco Mode chưa có phép đọc lại. Dùng chung một mô hình trạng thái cho cả bốn: hiển thị “Unknown” khi mở phiên kết nối mới, hiển thị lựa chọn vừa gửi sau khi đủ phản hồi, báo lỗi và hai kênh có thể lệch khi lần ghi thứ hai thất bại. Xây mô hình này thành phần dùng chung ở v0.3.0 trước khi thêm điều khiển thứ hai.
2. **Nghiệm thu bắt buộc.** Dùng CLI trên DC04 Pro FPGA 1.58 để ghi từng lựa chọn, ghi nhận số byte gửi, phản hồi khớp mã lệnh và volume trước/sau. Kiểm tra lại các điều khiển đã phát hành. Thử rút cáp giữa hai report của ít nhất một điều khiển mới.
3. **Nghiệm thu bổ sung khi có thiết bị.** Đo RMS hai kênh với tải giả, hoặc nghe thử có đối chứng, để xác nhận tác dụng của từng lựa chọn. Nếu chưa đo được, ghi rõ trong tài liệu kiểm chứng và release notes rằng app chỉ xác nhận DAC đã nhận lệnh.
4. **Lưu giữ sau khi mất nguồn.** Kiểm tra mỗi cài đặt còn giữ hay về mặc định sau khi rút/cắm. Nếu DAC quên cài đặt, cân nhắc tùy chọn tự gửi lại lần chọn cuối khi cắm lại. Tùy chọn này mặc định tắt và phải do người dùng bật.
5. **An toàn khi thử.** Thử Gain, Output Mode và Eco Mode ở volume thấp, tháo tai nghe khi chuyển chế độ. Bản web có thông báo “Settings updated — please reconnect USB”. Xác định cài đặt nào cần rút/cắm lại để có hiệu lực và báo điều đó trong popup.

## v0.2.2 · Popup Direct2D

1. Chuyển phần vẽ popup sang Direct2D/DirectWrite, lấy màu accent qua DWM, theo theme sáng/tối của hệ thống và cập nhật khi theme đổi.
2. Hỗ trợ chế độ tương phản cao và phát sự kiện Accessibility để trình đọc màn hình biết khi giá trị hoặc trạng thái điều khiển thay đổi.
3. Nghiệm thu ở DPI 100% và 150%, theme sáng và tối, khi rút/cắm DAC lúc popup đang mở. Hành vi volume và gain giữ nguyên như v0.2.1. Nếu thay đổi chưa sẵn sàng trước v0.3.0, phát hành cùng v0.3.0.

## v0.3.0 · Output Mode và Digital Filter

1. Thêm enum và bộ dựng hai report cho Output Mode và Digital Filter, có test byte cho từng lựa chọn. Dùng lại transport, worker và luồng hủy theo phiên của gain.
2. Đường ghi volume cũng ghi thanh ghi `0x09` nhưng ở channel 1 và 2. Kiểm tra trên DAC rằng đổi filter không làm thay đổi volume và đổi volume không làm mất filter vừa gửi.
3. Thử Boost ở volume thấp với tai nghe đã tháo. Nếu Boost cần rút/cắm lại mới có hiệu lực, popup phải báo rõ.

## v0.4.0 · Phím tắt và hiển thị âm lượng

1. Thêm hai phím tắt toàn hệ thống để tăng và giảm một nấc qua worker hiện có. Cho phép đổi tổ hợp, tắt phím tắt và lưu lựa chọn qua lần khởi động sau.
2. Khi DAC xác nhận mức mới, hiện ngắn gọn `DC04 Pro · 24/99` ở góc màn hình. Lớp hiển thị không lấy focus. Nếu tổ hợp đã bị ứng dụng khác giữ, báo rõ tổ hợp bị trùng.
3. Nghiệm thu trên Windows 11 với popup đóng. Thử bấm nhanh nhiều lần, chạm hai đầu dải, rút DAC khi đang chỉnh rồi cắm lại. Đối chiếu số hiện trên màn hình với mức đọc lại từ DAC. Lệnh từ trước khi rút phải được hủy.
4. Phím tắt dùng chung bước kiểm tra balance với slider. Trước v0.5.0, phím tắt bị khóa giống slider khi hai kênh lệch.

## v0.5.0 · Channel Balance

Balance không có thanh ghi riêng. Bản web lấy mã suy hao từ bảng volume rồi giảm mã của kênh được ưu tiên, giới hạn ở 0. Vì vậy balance đọc lại được qua hai thanh ghi volume, trừ khi volume gần mức tối đa khiến mã bị chặn. Hiện app khóa slider khi hai kênh lệch ([dc04/mod.rs](../tray/src/dc04/mod.rs)). Nếu người dùng chỉnh balance trên web, tray không chỉnh được volume cho tới v0.5.0.

1. Bắt đầu bằng công cụ CLI để đối chiếu mức giữa, lệch trái và lệch phải với bộ điều khiển của hãng. Kiểm tra ở nhiều mức volume vì cùng một cặp giá trị đọc về có thể chưa đủ để xác định balance.
2. Đưa balance vào mọi đường ghi volume: slider, con lăn và phím tắt. Khi đọc về một cặp mã lệch, suy ra nấc volume và balance. Nếu không suy ra được duy nhất, hiển thị trạng thái cần đồng bộ và cho người dùng chọn lại balance.
3. Thử rút cáp giữa lần ghi hai kênh. Chỉ mở chỉnh balance trong tray khi app nhận biết được trạng thái chưa xác nhận và có đường phục hồi đã kiểm chứng.
4. Nghiệm thu bằng cách chỉnh balance, đổi volume bằng mọi cách rồi đọc lại cả hai kênh. Khi gặp lỗi giữa lần ghi, app phải báo cần đồng bộ lại và chờ kết quả đọc trước thao tác tiếp theo.

## v0.6.0 · Eco Mode

1. Thêm đường ghi `writeCustomReg` và `writeReg2` theo bundle web, có test byte. Đây là đường truyền tray chưa dùng nên cần kiểm chứng riêng bằng CLI trước khi đưa vào worker.
2. Kiểm tra việc bật/tắt Eco Mode có ảnh hưởng tới gain, output mode hoặc volume hay không để giao diện phản ánh đúng hành vi đã đo.

## v0.7.0 · Hiển thị thay đổi từ nút vật lý

1. Thử trên DAC thật xem bấm nút có tạo sự kiện HID mà app nhận được không. App đã nhận diện và bỏ qua report nút `FE 01` khi ghép phản hồi ([protocol.rs](../tray/src/dc04/protocol.rs)), đây là điểm khởi đầu. Nếu phải đọc định kỳ, đo độ trễ hiển thị, CPU và số lần đọc lúc rảnh trước khi chọn chu kỳ.
2. Dùng lại lớp hiển thị của v0.4.0. Phân biệt thay đổi từ nút vật lý với lần ghi vừa được app xác nhận để mỗi thao tác chỉ hiện một lần.
3. Nghiệm thu khi popup đóng, khi giữ nút vật lý và sau khi máy sleep/wake. Khi rút DAC, app dừng đọc thiết bị cũ. Nếu đọc nền gây tải hoặc xung đột với thao tác chỉnh, giữ tính năng ở giai đoạn thử nghiệm.
4. Popup dùng nền Acrylic của DWM khi Windows bật hiệu ứng trong suốt và tắt tương phản cao, nếu không thì giữ nền đặc. Không thay đổi hành vi volume và cài đặt DAC. Kết quả kiểm chứng ở [dc04pro-v0.7.0-button-validation.md](../research/dc04pro-v0.7.0-button-validation.md).

## v0.8.0 · Preset theo tai nghe và mức trần

1. Cho phép lưu volume và balance hiện tại thành preset có tên, đặt mức trần và chọn preset từ menu chuột phải. Nếu mức lưu vượt trần, giao diện yêu cầu sửa trước khi lưu.
2. Mức trần áp lên nấc volume chung. Khi balance lệch, kênh to hơn không được vượt mã suy hao tương ứng với trần.
3. Dùng cùng một bước kiểm tra trần cho slider, con lăn, phím tắt và preset. Chỉ áp volume của preset khi người dùng chủ động chọn. Khi khởi động hoặc cắm lại DAC, đọc mức thực tế trước.
4. Nghiệm thu bằng hai preset có mức trần khác nhau. Thử mọi cách tăng volume, chuyển preset, khởi động lại và cắm lại DAC. Nếu nút vật lý đưa volume vượt trần, app hiển thị mức thực và cho phép hạ về trần.

## Việc bắt đầu ngay

Chốt popup Direct2D thành v0.2.2 hoặc giữ lại để phát hành cùng v0.3.0. Sau đó dựng mô hình trạng thái dùng chung cho cài đặt DAC, thêm lệnh CLI cho Output Mode và Digital Filter, rồi thử từng lựa chọn ở volume thấp với tai nghe đã tháo.

Xem thêm [thiết kế tray](system-design.md), [phân tích gain](../research/dc04pro-v0.2.0-gain-level.md), [kiểm chứng gain](../research/dc04pro-v0.2.0-gain-validation.md), [kết quả thử ghi hai kênh](../research/dc04pro-milestone-2.md) và [kiểm thử bản portable](../research/dc04pro-milestone-4.md).
