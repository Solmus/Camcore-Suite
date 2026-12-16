# Camcore Client V1.12 — Android (APK)

Versão Android (consumidor) do **Camcore Client**. Reaproveita a interface e o
protocolo do cliente Linux:

- Descoberta automática do **Camcore Server** por UDP (`8766`, broadcast/IP).
- Conexão direta por IP/porta ou automática por WebSocket (`8765`).
- Recebimento de vídeo H.264 (decodificado via WebCodecs) com fallback JPEG,
  áudio PCM 48 kHz, controles remotos (resolução,
  FPS, câmera, vídeo/áudio, rotação, espelhamento, ajuste e foco).
- Reconexão automática, estatísticas, seleção de dispositivos e encerramento
  remoto da sessão.

A câmera virtual (`/dev/video10`) é exclusiva do cliente Linux e não aparece na
versão Android.

## Pacote

- `applicationId`: `com.camcore.client` (instala lado a lado com o servidor
  `com.camcore.suite`)
- `versionCode`: 12 / `versionName`: `1.12`
- `minSdk`: 24 (Android 7.0) / `targetSdk`: 34
- Permissões: Internet, rede/Wi-Fi e multicast lock (descoberta UDP).

## Compilar

```bash
cd android-client
./gradlew assembleDebug     # APK de teste
./gradlew assembleRelease   # APK de release assinado
```

O release lê `android-client/keystore.properties` ou, se ausente, usa a
keystore do servidor em `android-server/keystore.properties`. Sem nenhuma delas,
o APK é gerado sem assinatura.

Saída: `android-client/app/build/outputs/apk/release/app-release.apk`

Cópia de distribuição: `dist/android-client/Camcore-Client-V1.12.apk`
(checksum em `dist/android-client/SHA256SUMS`).

## Como usar

1. Abra o **Camcore Server** no Android que vai enviar a câmera.
2. Abra o **Camcore Client** em outro Android na mesma rede Wi-Fi.
3. Aguarde a detecção automática ou toque em **Conectar** e informe o IP do
   servidor (porta padrão `8765`).
