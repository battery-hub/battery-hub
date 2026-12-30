<div align="center">

<img src=".github/readme/banner-pt.jpg" width="100%" alt="Battery Hub: O nível de bateria de todos os seus mouses, teclados, headsets e controles sem fio, em um só lugar no Windows." />

<p>
  <a href="README.md"><img src=".github/readme/lang-en.svg" height="34" alt="English" /></a>
  <a href="README.es.md"><img src=".github/readme/lang-es.svg" height="34" alt="Español" /></a>
  <a href="README.zh.md"><img src=".github/readme/lang-zh.svg" height="34" alt="简体中文" /></a>
  <a href="README.he.md"><img src=".github/readme/lang-he.svg" height="34" alt="עברית" /></a>
  <a href="README.pt.md"><img src=".github/readme/lang-pt-active.svg" height="34" alt="Português" /></a>
  <a href="README.ru.md"><img src=".github/readme/lang-ru.svg" height="34" alt="Русский" /></a>
</p>

<p>
  <a href="https://github.com/battery-hub/battery-hub/releases/latest"><img src=".github/readme/download-pt.svg" height="44" alt="Baixar para Windows" /></a>
  <a href="https://apps.microsoft.com/detail/9NNT29WSSV7S?cid=readme"><img src=".github/readme/store.svg" height="44" alt="Microsoft Store" /></a>
  <a href="https://battery-hub.github.io/battery-hub/coffee.html?from=readme"><img src=".github/readme/coffee-pt.svg" height="44" alt="Pague um café" /></a>
</p>

<p>
  <a href="https://github.com/battery-hub/battery-hub/releases/latest"><img src="https://img.shields.io/github/v/release/battery-hub/battery-hub?sort=semver" alt="Última versão" /></a>
  <a href="https://github.com/battery-hub/battery-hub/releases"><img src="https://img.shields.io/github/downloads/battery-hub/battery-hub/total" alt="Downloads" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/battery-hub/battery-hub" alt="Licença" /></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%2F%2011-0078D6" alt="Plataforma: Windows 10/11" />
</p>

</div>

O Battery Hub lê o nível de bateria dos seus dispositivos sem fio direto dos receptores, cabos e Bluetooth, mostra tudo em um painel ao vivo e na bandeja do sistema, e avisa antes que algum fique sem carga. É gratuito, de código aberto e roda inteiramente no seu PC.

<p align="center">
  <a href="#recursos">Recursos</a> •
  <a href="#instalação">Instalação</a> •
  <a href="#primeiros-passos">Primeiros passos</a> •
  <a href="#dispositivos-compatíveis">Dispositivos compatíveis</a> •
  <a href="#solução-de-problemas">Solução de problemas</a> •
  <a href="#privacidade">Privacidade</a>
</p>

<img src=".github/readme/tour-pt.png" width="100%" alt="O painel da bandeja com cada dispositivo e seu nível, e uma semana de histórico com o tempo restante, o consumo e a última recarga" />

## Recursos

- **Todos os dispositivos em um só lugar**: mouses, teclados, headsets e controles, cada um com um anel de carga colorido.
- **Ícones na bandeja**: um indicador de bateria ao vivo para cada dispositivo, ao lado do relógio.
- **Histórico e estimativas**: gráficos de 24 horas e 7 dias, ritmo de descarga, tempo restante e a última recarga.
- **Alertas de bateria fraca**: uma notificação do Windows no nível que você escolher, para todos os dispositivos ou para cada um.
- **Sabe quando um dispositivo está desligado**: mostra *Em repouso ou desligado* em vez de uma leitura antiga.
- **Configuração de dispositivos desconhecidos**: uma busca de 30 segundos encontra o nível de bateria dos dispositivos que não são reconhecidos automaticamente.
- **Sete idiomas**: English, Español, 简体中文, 繁體中文, עברית, Português e Русский.
- **Feito para o Windows 11**: temas claro e escuro, painel na bandeja, opção de reduzir animações e atualizações automáticas.

## Instalação

**Microsoft Store**

Baixe na [Microsoft Store](https://apps.microsoft.com/detail/9NNT29WSSV7S?cid=readme). A loja instala sem o aviso do SmartScreen e mantém o app atualizado.

**Instalador**

Baixe `Battery-Hub-Installer-x.y.z.exe` da [versão mais recente](https://github.com/battery-hub/battery-hub/releases/latest) e execute. O Battery Hub é instalado para o usuário atual e não precisa de permissões de administrador.

**Gerenciador de Pacotes do Windows**

```powershell
winget install DORON177.BatteryHub
```

> [!NOTE]
> O instalador não tem assinatura digital, então o Windows SmartScreen pode mostrar **"O Windows protegeu o computador"**. Selecione **Mais informações → Executar assim mesmo**. Certificados de assinatura têm um custo anual que este projeto gratuito não consegue pagar.

> [!WARNING]
> O Battery Hub só é publicado em [github.com/battery-hub/battery-hub](https://github.com/battery-hub/battery-hub), [battery-hub.github.io/battery-hub](https://battery-hub.github.io/battery-hub/), na [Microsoft Store](https://apps.microsoft.com/detail/9NNT29WSSV7S?cid=readme) e no winget (`DORON177.BatteryHub`). Outros sites que usam o nome, como battery-hub.net, não são este projeto. Não baixe deles.

<details>
<summary><strong>Verificar um download</strong></summary>
<br>

Cada versão inclui um `SHA256SUMS.txt`. As versões 2.x são compiladas e publicadas pelo [GitHub Actions](.github/workflows/release.yml) a partir de um commit com tag; a 3.0.0 foi compilada no PC do desenvolvedor a partir do código da tag `v3.0.0` e enviada de lá. Na pasta para onde você baixou o instalador, execute:

```powershell
Get-FileHash .\Battery-Hub-Installer-*.exe -Algorithm SHA256
```

e compare o hash com o do `SHA256SUMS.txt` dessa versão. Você também pode pesquisar o mesmo hash no [VirusTotal](https://www.virustotal.com/gui/home/search) para ver os resultados de verificação desse arquivo exato.

</details>

## Primeiros passos

### Adicionar um dispositivo

Abra **Adicionar dispositivo**. Os dispositivos que o Battery Hub reconhece aparecem como **Compatível**: basta clicar em **Adicionar**. Para qualquer outro, clique em **Configurar**:

1. Inicie a busca de 30 segundos.
2. Desligue e ligue o dispositivo durante a busca. Muitos dispositivos sem fio só informam a bateria ao ligar.
3. Escolha o valor que corresponde ao nível de bateria atual.
4. Se o dispositivo usar outra escala, digite o nível real e o Battery Hub fará a conversão a partir daí.

### O painel

Cada cartão mostra o nível com um anel verde, amarelo ou vermelho, se está carregando, o tempo restante e a idade da leitura. Clique em um cartão para ver o histórico completo. No menu ⋯ você pode renomear um dispositivo, trocar o ícone ou ocultá-lo, e pode arrastar os cartões para reorganizá-los. Dispositivos ocultos mantêm a configuração, deixam de ser consultados e podem ser restaurados a qualquer momento.

### Configurações

Idioma, tema, densidade dos cartões, reduzir animações, nível de bateria fraca, ícones na bandeja, iniciar com o Windows e intervalo de atualização.

## Dispositivos compatíveis

O Battery Hub lê diretamente centenas de dispositivos da Logitech, Razer, SteelSeries, HyperX, Corsair, ASUS, Sony, MCHOSE, VXE, ATK, VGN, Redragon e muitas outras marcas, além de controles de Xbox, PlayStation, Nintendo, 8BitDo e Flydigi e qualquer dispositivo Bluetooth que informe a bateria ao Windows. A maioria dos outros pode ser adicionada com **Configurar**.

Veja a [lista completa de dispositivos](README.md#supported-devices) (em inglês) ou a do [site](https://battery-hub.github.io/battery-hub/). Se um dispositivo não funcionar direito, [avise-nos](https://github.com/battery-hub/battery-hub/issues/new?template=device-support.yml).

## Solução de problemas

- **Algo não está funcionando.** Abra **Configurações → Ajuda** e clique em **Verificar**. Ele testa a instalação, o PC e os dispositivos, mostra onde está o problema e pode abrir um pedido de suporte já preenchido.
- **O ícone não aparece na barra de tarefas.** O Windows esconde ícones novos atrás da seta **^**. Arraste o ícone do Battery Hub de lá para a barra de tarefas, ou ative-o em **Configurações → Personalização → Barra de tarefas → Outros ícones da bandeja do sistema** do Windows.
- **Um dispositivo não é reconhecido.** Depois de duas buscas sem resultado, ou três leituras com falha seguidas, aparece o botão **Enviar relatório do dispositivo**. Ele abre no GitHub um pedido já preenchido para você revisar e enviar.
- **A busca não captura nada.** Execute de novo e desligue e ligue o dispositivo durante a busca.
- **"Não é possível ler a bateria deste dispositivo."** Alguns dispositivos bloqueiam as consultas de bateria no driver e não podem ser lidos.
- **O MCHOSE V9 Turbo+ mostra "needs Python + hid module".** Só a versão 2 lê este headset via Python. Atualize para a versão 3, que não precisa dele.
- **Os logs** são gravados em `%APPDATA%\battery-hub-rust\battery-hub.log`.

## Privacidade

O Battery Hub roda inteiramente no seu PC e não coleta nada. Ele só se conecta ao GitHub: para procurar e baixar atualizações, e para a verificação de versão em **Configurações → Ajuda**. Relatórios de dispositivos e pedidos de suporte abrem no navegador um formulário do GitHub já preenchido, e nada é enviado até que você mesmo envie. O histórico de bateria e as configurações ficam em `%APPDATA%\battery-hub-rust`.

## Como contribuir

Pedidos de dispositivos, traduções e pull requests são bem-vindos. Veja [CONTRIBUTING.md](CONTRIBUTING.md) para começar, [CHANGELOG.md](CHANGELOG.md) para o histórico de versões e [SECURITY.md](SECURITY.md) para relatar um problema de segurança.

## Agradecimentos

Os protocolos dos dispositivos se baseiam no trabalho destes projetos de código aberto, e cada driver cita suas fontes: [HeadsetControl](https://github.com/Sapd/HeadsetControl), [OpenRazer](https://github.com/openrazer/openrazer), [rivalcfg](https://github.com/flozz/rivalcfg), [openinzone](https://github.com/penguinwokrs/openinzone), [SDL](https://github.com/libsdl-org/SDL), [OpenLinkHub](https://github.com/jurkovic-nikola/OpenLinkHub), [HaloBattery](https://github.com/HeyOkay/HaloBattery), os drivers HID do kernel Linux.

## Apoie o projeto

O Battery Hub é gratuito e vai continuar sendo. Se ele te salvou de um mouse descarregado no meio da partida, você pode [pagar um café](https://battery-hub.github.io/battery-hub/coffee.html?from=readme). Isso ajuda a manter o projeto e a adicionar mais dispositivos.

## Licença

[MIT](LICENSE) © 2026 Battery Hub contributors
