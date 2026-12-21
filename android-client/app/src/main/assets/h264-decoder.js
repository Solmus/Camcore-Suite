'use strict';

/*
 * Camcore Client V1.13 - decodificador H.264 (Annex-B) via WebCodecs.
 *
 * O servidor Android V1.12 envia cada access unit H.264 em Annex-B no binário
 * tipo 3, com SPS/PPS anexados antes de cada IDR. Este módulo separa os NALs,
 * monta a descrição avcC e alimenta um VideoDecoder de baixa latência.
 */
(function () {
  function splitAnnexB(bytes) {
    const nals = [];
    let i = 0;
    let start = -1;
    const len = bytes.length;
    while (i + 2 < len) {
      let sc = -1;
      let scLen = 3;
      if (bytes[i] === 0 && bytes[i + 1] === 0 && bytes[i + 2] === 1) {
        sc = i;
        scLen = 3;
      } else if (i + 3 < len && bytes[i] === 0 && bytes[i + 1] === 0 && bytes[i + 2] === 0 && bytes[i + 3] === 1) {
        sc = i;
        scLen = 4;
      }
      if (sc < 0) { i++; continue; }
      if (start >= 0) {
        const nalEnd = sc;
        if (nalEnd > start + scLen - 3) { /* mantém só NALs não vazios abaixo */ }
        const end = trimTrailingZeros(bytes, start, nalEnd);
        if (end > start) nals.push(bytes.subarray(start, end));
      }
      start = sc + scLen;
      i = start;
    }
    if (start >= 0 && start < len) {
      const end = trimTrailingZeros(bytes, start, len);
      if (end > start) nals.push(bytes.subarray(start, end));
    }
    return nals;
  }

  function trimTrailingZeros(bytes, start, end) {
    let e = end;
    while (e > start && bytes[e - 1] === 0) e--;
    return e;
  }

  function buildAvcC(sps, pps) {
    const spsLen = sps.length;
    const ppsLen = pps.length;
    const out = new Uint8Array(11 + 2 + spsLen + 1 + 2 + ppsLen);
    let p = 0;
    out[p++] = 1;              // configurationVersion
    out[p++] = sps[1];         // AVCProfileIndication
    out[p++] = sps[2];         // profile_compatibility
    out[p++] = sps[3];         // AVCLevelIndication
    out[p++] = 0xff;           // lengthSizeMinusOne = 3 (NAL de 4 bytes)
    out[p++] = 0xe1;           // numOfSequenceParameterSets = 1
    out[p++] = (spsLen >> 8) & 0xff;
    out[p++] = spsLen & 0xff;
    out.set(sps, p); p += spsLen;
    out[p++] = 1;              // numOfPictureParameterSets = 1
    out[p++] = (ppsLen >> 8) & 0xff;
    out[p++] = ppsLen & 0xff;
    out.set(pps, p);
    return out;
  }

  function codecStringForSps(sps) {
    const hex = (b) => b.toString(16).padStart(2, '0');
    return 'avc1.' + hex(sps[1]) + hex(sps[2]) + hex(sps[3]);
  }

  function bytesEqual(a, b) {
    if (!a || !b || a.length !== b.length) return false;
    for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return false;
    return true;
  }

  /**
   * Cria um player H.264.
   * @param {{onFrame:Function, onError:Function, onConfig:Function}} options
   */
  function createH264Decoder(options) {
    const opts = options || {};
    let decoder = null;
    let sps = null;
    let pps = null;
    let configuredCodec = '';
    let configuredSps = null;
    let configuredPps = null;
    let waitingKey = true;
    let timestampUs = 0;
    let failed = false;
    let preferHardware = true;

    function closeDecoder() {
      if (decoder) {
        try {
          if (decoder.state !== 'closed') decoder.close();
        } catch (_) {}
        decoder = null;
      }
    }

    function configure(spsBytes, ppsBytes) {
      closeDecoder();
      const description = buildAvcC(spsBytes, ppsBytes);
      const codec = codecStringForSps(spsBytes);
      const config = {
        codec,
        description,
        optimizeForLatency: true
      };
      if (preferHardware) config.hardwareAcceleration = 'prefer-hardware';
      try {
        decoder = new VideoDecoder({
          output: (frame) => {
            try {
              if (opts.onFrame) opts.onFrame(frame);
              else frame.close();
            } catch (_) {
              try { frame.close(); } catch (_) {}
            }
          },
          error: (err) => {
            failed = true;
            preferHardware = false;
            configuredCodec = '';
            configuredSps = null;
            configuredPps = null;
            try { closeDecoder(); } catch (_) {}
            if (opts.onError) opts.onError(err);
          }
        });
      } catch (err) {
        failed = true;
        if (opts.onError) opts.onError(err);
        return false;
      }
      try {
        decoder.configure(config);
      } catch (err) {
        // Fallback sem preferência de hardware (WebView/Cromo antigo).
        try {
          closeDecoder();
          decoder = new VideoDecoder({
            output: (frame) => {
              try {
                if (opts.onFrame) opts.onFrame(frame);
                else frame.close();
              } catch (_) {
                try { frame.close(); } catch (_) {}
              }
            },
            error: (e2) => {
              failed = true;
              preferHardware = false;
              configuredCodec = '';
              configuredSps = null;
              configuredPps = null;
              try { closeDecoder(); } catch (_) {}
              if (opts.onError) opts.onError(e2);
            }
          });
          decoder.configure({ codec, description, optimizeForLatency: true });
        } catch (err2) {
          failed = true;
          try { closeDecoder(); } catch (_) {}
          if (opts.onError) opts.onError(err2);
          return false;
        }
      }
      configuredCodec = codec;
      configuredSps = spsBytes.slice();
      configuredPps = ppsBytes.slice();
      waitingKey = true;
      failed = false;
      if (opts.onConfig) {
        try { opts.onConfig({ codec, spsLength: spsBytes.length, ppsLength: ppsBytes.length }); } catch (_) {}
      }
      return true;
    }

    function feed(payload) {
      if (!payload || !payload.length) return;
      if (typeof VideoDecoder === 'undefined' || typeof EncodedVideoChunk === 'undefined') return;
      const nals = splitAnnexB(payload);
      if (!nals.length) return;

      let hasIdr = false;
      const dataNals = [];
      let newSps = null;
      let newPps = null;
      for (const nal of nals) {
        const type = nal[0] & 0x1f;
        if (type === 7) {
          newSps = nal.slice();
        } else if (type === 8) {
          newPps = nal.slice();
        } else {
          if (type === 5) hasIdr = true;
          dataNals.push(nal);
        }
      }
      if (newSps) sps = newSps;
      if (newPps) pps = newPps;

      if (!sps || !pps || sps.length < 4) return;

      const spsChanged = !configuredSps || !bytesEqual(configuredSps, sps) ||
        !configuredPps || !bytesEqual(configuredPps, pps);
      if (!decoder || failed || spsChanged) {
        // Só (re)configura quando tem um keyframe para começar limpo.
        if (!hasIdr) return;
        if (!configure(sps, pps)) return;
      }
      if (waitingKey) {
        if (!hasIdr) return;
        waitingKey = false;
      }
      if (!dataNals.length) return;
      if (decoder.state !== 'configured') return;
      if (decoder.decodeQueueSize > 8) {
        // Não descarta P-frames; apenas evita acumular ainda mais fila.
        return;
      }

      // Monta access unit em AVCC (NALs com tamanho de 4 bytes).
      let total = 0;
      for (const nal of dataNals) total += 4 + nal.length;
      const avcc = new Uint8Array(total);
      let p = 0;
      for (const nal of dataNals) {
        const l = nal.length;
        avcc[p++] = (l >> 24) & 0xff;
        avcc[p++] = (l >> 16) & 0xff;
        avcc[p++] = (l >> 8) & 0xff;
        avcc[p++] = l & 0xff;
        avcc.set(nal, p);
        p += l;
      }
      timestampUs += 33333;
      try {
        decoder.decode(new EncodedVideoChunk({
          type: hasIdr ? 'key' : 'delta',
          timestamp: timestampUs,
          data: avcc
        }));
      } catch (err) {
        failed = true;
        try { closeDecoder(); } catch (_) {}
        if (opts.onError) opts.onError(err);
      }
    }

    function reset() {
      closeDecoder();
      sps = null;
      pps = null;
      configuredCodec = '';
      configuredSps = null;
      configuredPps = null;
      waitingKey = true;
      failed = false;
    }

    function destroy() {
      reset();
    }

    return {
      feed,
      reset,
      destroy,
      get configured() { return !!decoder && decoder.state === 'configured'; },
      get codec() { return configuredCodec; }
    };
  }

  window.CamcoreH264 = createH264Decoder;
  window.CamcoreH264Support = function () {
    return typeof VideoDecoder !== 'undefined' && typeof EncodedVideoChunk !== 'undefined';
  };
})();
