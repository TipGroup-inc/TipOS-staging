#!/usr/bin/env ruby
# Patches binários do Xorg 21.1.13 para a userland TipOS.
#
# Variáveis:
#   XORG_SRC  binário original (padrão: build/XORG)
#   XORG_DST  binário de saída (padrão: rootfs-extra/bin/XORG)
#
# Os patches XKB (/bin/sh -> def, RunXkbComp e call free) só são aplicados
# quando o binário de origem ainda contém "/bin/sh". O patch do fallback de
# input (libinput -> mouse) é sempre aplicado.

require 'pathname'

ROOT = Pathname.new(__FILE__).realpath.dirname.dirname
src = ENV.fetch('XORG_SRC', (ROOT + 'build/XORG').to_s)
dst = ENV.fetch('XORG_DST', (ROOT + 'rootfs-extra/bin/XORG').to_s)

data = File.binread(src).b

BASE = 0x4000_0000
RUN_OFF = 0x13_1B3D
FREE_VA = 0x24_FAE0
TEXT_LO = 0x5_5180
TEXT_HI = TEXT_LO + 0x21_512E

sh_off = data.index("/bin/sh\0".b)
nops = 0
sh_va = nil

if sh_off
  sh_va = BASE + sh_off

  # "/bin/sh\0" -> "def\0\0\0\0\0" (string sacrificada)
  data[sh_off, 8] = "def\0\0\0\0\0".b

  # entrada de RunXkbComp -> movabs rax,&"def"; ret
  stub = [0x48, 0xB8].pack('C*') + [sh_va].pack('Q<') + [0xC3].pack('C')
  data[RUN_OFF, stub.bytesize] = stub

  # NOP em todo `call free` na faixa de código XKB
  (TEXT_LO...(TEXT_HI - 5)).each do |i|
    next unless data.getbyte(i) == 0xE8
    rel = data[i + 1, 4].unpack1('l<')
    if i + 5 + rel == FREE_VA && i >= 0x13_0000 && i <= 0x16_0000
      data[i, 5] = "\x0f\x1f\x44\x00\x00".b
      nops += 1
    end
  end
else
  warn 'aviso: /bin/sh ausente; patches XKB ignorados'
end

# fallback de input: "libinput" -> "mouse" (driver embutido que carrega).
input_off = data.index("libinput\0".b)
abort 'erro: string libinput nao encontrada' unless input_off
data[input_off, 8] = "mouse\0\0\0".b

File.binwrite(dst, data)

printf("input_off=0x%X sh_off=%s sh_va=%s run_off=0x%X calls_nop=%d\n",
       input_off,
       sh_off ? format('0x%X', sh_off) : 'n/a',
       sh_va ? format('0x%X', sh_va) : 'n/a',
       RUN_OFF,
       nops)
head = data[RUN_OFF, 12].unpack('C*').map { |b| format('%02x', b) }.join(' ')
puts "bytes iniciais RunXkbComp: #{head}"
