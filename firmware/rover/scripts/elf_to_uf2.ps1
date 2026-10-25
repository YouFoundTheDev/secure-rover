param(
    [Parameter(Mandatory = $true)]
    [string]$InputElf,

    [Parameter(Mandatory = $true)]
    [string]$OutputUf2,

    [uint32]$FamilyId = 3834380121
)

$ErrorActionPreference = "Stop"

function Read-U16([byte[]]$Bytes, [int]$Offset) {
    return [BitConverter]::ToUInt16($Bytes, $Offset)
}

function Read-U32([byte[]]$Bytes, [int]$Offset) {
    return [BitConverter]::ToUInt32($Bytes, $Offset)
}

function Write-U32([byte[]]$Bytes, [int]$Offset, [uint32]$Value) {
    [Array]::Copy([BitConverter]::GetBytes($Value), 0, $Bytes, $Offset, 4)
}

$elf = [System.IO.File]::ReadAllBytes($InputElf)

if ($elf.Length -lt 52 -or $elf[0] -ne 0x7f -or $elf[1] -ne 0x45 -or $elf[2] -ne 0x4c -or $elf[3] -ne 0x46) {
    throw "Input is not an ELF file."
}

if ($elf[4] -ne 1 -or $elf[5] -ne 1) {
    throw "Only 32-bit little-endian ELF files are supported."
}

$programHeaderOffset = Read-U32 $elf 28
$programHeaderEntrySize = Read-U16 $elf 42
$programHeaderCount = Read-U16 $elf 44

$segments = New-Object System.Collections.Generic.List[object]

for ($i = 0; $i -lt $programHeaderCount; $i++) {
    $ph = $programHeaderOffset + ($i * $programHeaderEntrySize)
    $type = Read-U32 $elf $ph
    if ($type -ne 1) {
        continue
    }

    $offset = Read-U32 $elf ($ph + 4)
    $vaddr = Read-U32 $elf ($ph + 8)
    $paddr = Read-U32 $elf ($ph + 12)
    $filesz = Read-U32 $elf ($ph + 16)

    if ($filesz -eq 0) {
        continue
    }

    $addr = if ($paddr -ne 0) { $paddr } else { $vaddr }
    $end = $offset + $filesz
    if ($end -gt $elf.Length) {
        throw "ELF segment extends beyond file length."
    }

    if ($addr -lt 0x10000000 -or $addr -ge 0x11000000) {
        continue
    }

    $data = New-Object byte[] $filesz
    [Array]::Copy($elf, $offset, $data, 0, $filesz)
    $segments.Add([pscustomobject]@{
        Address = [uint32]$addr
        Length = [uint32]$filesz
        Data = $data
    })
}

if ($segments.Count -eq 0) {
    throw "No loadable flash ELF segments found."
}

$minAddress = ($segments | Measure-Object -Property Address -Minimum).Minimum
$maxAddress = 0
foreach ($segment in $segments) {
    $end = $segment.Address + $segment.Length
    if ($end -gt $maxAddress) {
        $maxAddress = $end
    }
}

$baseAddress = [uint32]($minAddress - ($minAddress % 256))
$totalLength = [int]($maxAddress - $baseAddress)
$paddedLength = [int]([Math]::Ceiling($totalLength / 256.0) * 256)
$image = New-Object byte[] $paddedLength

foreach ($segment in $segments) {
    $dest = [int]($segment.Address - $baseAddress)
    [Array]::Copy($segment.Data, 0, $image, $dest, $segment.Length)
}

$blockCount = [int]($paddedLength / 256)
$out = New-Object byte[] ($blockCount * 512)

for ($i = 0; $i -lt $blockCount; $i++) {
    $base = $i * 512
    $payload = New-Object byte[] 256
    [Array]::Copy($image, $i * 256, $payload, 0, 256)

    Write-U32 $out ($base + 0) 171066965
    Write-U32 $out ($base + 4) 2656915799
    Write-U32 $out ($base + 8) 0x00002000
    Write-U32 $out ($base + 12) ([uint32]($baseAddress + ($i * 256)))
    Write-U32 $out ($base + 16) 256
    Write-U32 $out ($base + 20) $i
    Write-U32 $out ($base + 24) $blockCount
    Write-U32 $out ($base + 28) $FamilyId
    [Array]::Copy($payload, 0, $out, $base + 32, 256)
    Write-U32 $out ($base + 508) 179400496
}

[System.IO.File]::WriteAllBytes($OutputUf2, $out)
Write-Host "Wrote $OutputUf2 ($blockCount UF2 blocks)"
